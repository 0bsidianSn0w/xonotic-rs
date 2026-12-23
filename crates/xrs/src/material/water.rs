// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c and engine/mathlib.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Water, mirror and camera surfaces: which plane a surface is on.

use super::env::{material as mf, max, min, Env, WaterPlane};
use super::texture;
use crate::matrix::Matrix4x4;
use crate::rsurf::state::{NEED_NOGAPS, NEED_NORMAL, NEED_VERTEX};
use crate::shadow::Plane;
use crate::sys::msurface_t;
use core::ffi::c_int;
use core::ptr::{addr_of_mut, null_mut};
use core::slice::from_raw_parts;

/// `Matrix4x4_Transform3x3`
fn rotate(m: &Matrix4x4, v: &[f32; 3]) -> [f32; 3] {
    m.m.first_chunk::<3>().unwrap().map(|m| v[0] * m[0] + v[1] * m[1] + v[2] * m[2])
}

/// `VectorNormalize`
fn normalize(v: [f32; 3]) -> [f32; 3] {
    let d = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    let d = if d != 0.0 { (1.0 / (d as f64).sqrt()) as f32 } else { d };
    v.map(|c| c * d)
}

/// what the vertices of a water surface say about its plane
struct Shape {
    mins: [f32; 3],
    maxs: [f32; 3],
    center: [f32; 3],
    /// facing `view`
    plane: Plane,
}

/// The plane through the middle of the bounds, with the average normal. There is at least one vertex.
fn shape(m: &Matrix4x4, vertices: &[[f32; 3]], normals: &[[f32; 3]], view: &[f32; 3]) -> Shape {
    let mut mins = m.transform(&vertices[0]);
    let mut maxs = mins;
    let mut normal = rotate(m, &normals[0]);
    for (v, n) in vertices.iter().zip(normals).skip(1) {
        let (v, n) = (m.transform(v), rotate(m, n));
        for i in 0..3 {
            normal[i] += n[i];
            mins[i] = min(mins[i], v[i]);
            maxs[i] = max(maxs[i], v[i]);
        }
    }
    let center = [0, 1, 2].map(|i| 0.5 * mins[i] + 0.5 * maxs[i]);
    let normal = normalize(normalize(normal));
    let mut plane = Plane { normal, dist: center[0] * normal[0] + center[1] * normal[1] + center[2] * normal[2], axis: 0, signbits: 0 };
    plane.classify();
    if plane.diff(view) < 0.0 {
        plane.normal = plane.normal.map(|c| -c);
        plane.dist *= -1.0;
        plane.classify();
    }
    Shape { mins, maxs, center, plane }
}

/// the best matching plane with this camera, and how far off it is
fn closest(planes: &[WaterPlane], plane: &Plane, camera: c_int) -> Option<(usize, f32)> {
    let mut best = None;
    for (i, p) in planes.iter().enumerate().filter(|(_, p)| p.camera_entity == camera) {
        let (a, b) = (&plane.normal, &p.plane.normal);
        let turned = 1.0 - (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]);
        let score = (turned as f64 + ((plane.dist - p.plane.dist) as f64).abs() * 0.001f32 as f64) as f32;
        if best.is_none_or(|(_, bestscore)| bestscore > score) {
            best = Some((i, score));
        }
    }
    best
}

/// `R_Water_AddWaterPlane` without the PVS: adds the surface to a matching plane of this frame, or adds a plane.
/// Returns the plane (null if there is none) and the middle of the surface.
///
/// # Safety
/// `env` as the engine sets it up, `surface` belongs to the active entity.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_add_waterplane(env: *const Env, surface: *const msurface_t, center: *mut [f32; 3]) -> *mut WaterPlane {
    let env = &*env;
    let t = texture::current(env, (*surface).texture);
    let s = addr_of_mut!((*env.rsurface).s);
    (*s).texture = t;
    (env.prepare)(s, env.rsurf_env, NEED_VERTEX | NEED_NORMAL | NEED_NOGAPS, 1, &surface);
    let count = (*s).batchnumvertices;
    // if the model has no normals, it's probably off-screen and they were not generated, so don't add it anyway
    if (*s).batch.normal3f.data.is_null() || count < 1 {
        return null_mut();
    }
    let vectors = |p: *mut f32| from_raw_parts(p as *const [f32; 3], count as usize);
    let shape = shape(&(*s).matrix, vectors((*s).batch.vertex3f.data), vectors((*s).batch.normal3f.data), &*env.view_origin);
    *center = shape.center;

    let water = &mut *env.water;
    let known = &water.waterplanes[..(water.numwaterplanes.max(0) as usize).min(water.waterplanes.len())];
    let p = match closest(known, &shape.plane, (*t).camera_entity) {
        // merge mins/maxs when we're adding this surface to the plane (a NaN counts as a match)
        Some((i, score)) if !(score > 0.001) => {
            let p = &mut water.waterplanes[i];
            for i in 0..3 {
                p.mins[i] = min(p.mins[i], shape.mins[i]);
                p.maxs[i] = max(p.maxs[i], shape.maxs[i]);
            }
            p
        }
        // if this surface does not fit any known plane rendered this frame, add one
        _ => {
            let i = water.numwaterplanes;
            if i >= water.maxwaterplanes {
                return null_mut(); // We're totally screwed.
            }
            let Some(p) = water.waterplanes.get_mut(i as usize) else { return null_mut() };
            water.numwaterplanes += 1;
            p.plane = shape.plane;
            p.materialflags = 0;
            p.pvsvalid = false;
            p.camera_entity = (*t).camera_entity;
            p.mins = shape.mins;
            p.maxs = shape.maxs;
            p
        }
    };
    p.materialflags |= (*t).currentmaterialflags;
    p
}

/// `RSurf_FindWaterPlaneForSurface`: the plane closest to the surface's vertices, by index, or -1.
///
/// It may be a totally unrelated plane. That's fine: rendering one larger batch with useless stuff (backface culled
/// for example) can be better than several smaller ones.
///
/// # Safety
/// `env` as the engine sets it up, with a current texture; `surface` belongs to the active entity.
pub unsafe fn find(env: &Env, surface: *const msurface_t) -> c_int {
    let s = addr_of_mut!((*env.rsurface).s);
    let camera = (*(*s).texture).camera_entity;
    let water = &*env.water;
    let mut vertices: Option<&[[f32; 3]]> = None;
    let mut best: Option<(c_int, f32)> = None;
    for (i, p) in water.waterplanes.iter().enumerate().take(water.numwaterplanes.max(0) as usize) {
        if p.camera_entity != camera {
            continue;
        }
        let vertices = *vertices.get_or_insert_with(|| {
            (env.prepare)(s, env.rsurf_env, NEED_VERTEX, 1, &surface);
            match (*s).batchnumvertices {
                n if n > 0 => from_raw_parts((*s).batch.vertex3f.data.offset((*s).batchfirstvertex as isize * 3) as *const [f32; 3], n as usize),
                _ => &[],
            }
        });
        if vertices.is_empty() {
            break;
        }
        let m = &(*s).matrix;
        let d = vertices.iter().fold(0.0f32, |d, v| d + p.plane.diff(&m.transform(v)).abs());
        if best.is_none_or(|(_, bestd)| bestd > d) {
            best = Some((i as c_int, d));
        }
    }
    best.map_or(-1, |(i, _)| i)
}

/// whether a surface like this is on a water plane
pub fn is_water(flags: c_int) -> bool {
    flags & (mf::WATERSHADER | mf::REFRACTION | mf::REFLECTION | mf::CAMERA) != 0
}
