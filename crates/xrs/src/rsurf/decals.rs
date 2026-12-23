// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c and engine/polygon.c (PolygonF_Clip) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Decals: marks on models, which are pieces clipped out of the model's own triangles.

use super::light::fog_vertex;
use super::simd::{cross, dot, inv_length, sub, V};
use super::state::{Env, RSurface};
use crate::matrix::Matrix4x4;
use crate::sys::{decalsystem_t, msurface_t, tridecal_t};
use core::ffi::{c_int, c_uint};
use core::ptr::addr_of;

/// a new decal, in the space of the entity it goes on (xrs_decalsplat_t in gl_rmain.c)
#[repr(C)]
pub struct Splat {
    /// R_DecalSystem_Expand: makes room for more decals
    pub expand: unsafe extern "C" fn(*mut decalsystem_t),
    /// the box it is in, normals pointing in
    pub planes: [[f32; 4]; 6],
    /// from the model to the box, -1 to 1
    pub projection: Matrix4x4,
    pub color: [f32; 4],
    /// s1 t1 s2 t2
    pub tcrange: [f32; 4],
    /// cl_decals_bias, how far off the surface to put it
    pub bias: f32,
    pub intensity: f32,
    pub decalsequence: c_uint,
    /// textures with one of these get no decals
    pub skipmaterialflags: c_int,
    pub skipsurfaceflags: c_int,
    /// the model is animated: keep whole triangles, their vertices are looked up again every frame
    pub dynamic: bool,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<Splat>() == 224 && core::mem::offset_of!(Splat, dynamic) == 220);

/// a triangle cut by 6 planes can't get more corners
const MAX_POINTS: usize = 9;

struct Polygon {
    n: usize,
    points: [[f32; 3]; MAX_POINTS],
}

impl Polygon {
    /// `PolygonF_Clip` with its epsilon 1/64: the part in front of the plane. Returns whether anything is left.
    ///
    /// The C could write more than 9 points if rounding (or a NaN) makes a polygon cross a plane more than twice; here
    /// it is cut off at 9.
    #[inline]
    fn clip(&mut self, plane: &[f32; 4]) -> bool {
        const EPSILON: f32 = 1.0 / 64.0;
        let n = self.n;
        let mut dist = [0.0; MAX_POINTS];
        let mut all = true;
        for (dist, p) in dist.iter_mut().zip(&self.points[..n]) {
            *dist = p[0] * plane[0] + p[1] * plane[1] + p[2] * plane[2] - plane[3];
            all &= *dist >= -EPSILON;
        }
        if all {
            // nothing is cut off
            return n >= 3;
        }
        let from = self.points;
        let mut count = 0;
        let mut push = |p: [f32; 3]| {
            if count < MAX_POINTS {
                self.points[count] = p;
                count += 1;
            }
        };
        for i in 0..n {
            let next = if i + 1 < n { i + 1 } else { 0 };
            let (p, pdist) = (&from[i], dist[i]);
            let (q, qdist) = (&from[next], dist[next]);
            if pdist >= -EPSILON {
                push(*p);
            }
            if (pdist > EPSILON && qdist < -EPSILON) || (pdist < -EPSILON && qdist > EPSILON) {
                let frac = pdist / (pdist - qdist);
                push([p[0] + frac * (q[0] - p[0]), p[1] + frac * (q[1] - p[1]), p[2] + frac * (q[2] - p[2])]);
            }
        }
        self.n = count;
        count >= 3
    }
}

#[derive(Clone, Copy)]
struct Corner {
    v: [f32; 3],
    tc: [f32; 2],
    c: [f32; 4],
}

/// `R_DecalSystem_SpawnTriangle`
unsafe fn spawn_triangle(decalsystem: *mut decalsystem_t, splat: &Splat, corners: [&Corner; 3], triangleindex: c_int, surfaceindex: c_int) {
    if (*decalsystem).maxdecals <= (*decalsystem).numdecals {
        (splat.expand)(decalsystem);
    }
    let ds = &mut *decalsystem;
    let [v0, v1, v2] = corners.map(|c| c.v);
    // TriangleNormal
    let normal = cross(&sub(&v0, &v1), &sub(&v2, &v1));
    let l = inv_length(dot(&normal, &normal));
    let normal = [normal[0] * l, normal[1] * l, normal[2] * l];
    ds.decals.add(ds.numdecals as usize).write(tridecal_t {
        texcoord2f: corners.map(|c| c.tc),
        vertex3f: [v0, v1, v2],
        color4f: corners.map(|c| c.c),
        plane: [normal[0], normal[1], normal[2], dot(&v0, &normal)],
        lived: 0.0,
        triangleindex,
        surfaceindex,
        decalsequence: splat.decalsequence,
    });
    ds.numdecals += 1;
}

/// `R_DecalSystem_SplatTriangle`: the part of a model's triangle that the decal covers, if any, becomes decals
unsafe fn splat_triangle(decalsystem: *mut decalsystem_t, rs: &RSurface, splat: &Splat, triangleindex: c_int, surfaceindex: c_int) {
    let e = &*(rs.model.element3i.data.offset(triangleindex as isize * 3) as *const [c_int; 3]);
    let vertex3f = rs.model.vertex3f.data;
    let vertex = |i: c_int| *(vertex3f.offset(i as isize * 3) as *const [f32; 3]);
    let mut polygon = Polygon { n: 3, points: [[0.0; 3]; MAX_POINTS] };
    let normal3f = rs.model.normal3f.data;
    for (p, &i) in polygon.points.iter_mut().zip(e) {
        *p = vertex(i);
        if !normal3f.is_null() {
            let n = &*(normal3f.offset(i as isize * 3) as *const [f32; 3]);
            for k in 0..3 {
                p[k] += splat.bias * n[k];
            }
        }
    }
    // clip by each of the box planes formed from the projection matrix
    // if anything survives, we emit the decal
    for plane in &splat.planes {
        if !polygon.clip(plane) {
            return;
        }
    }
    // some part of the triangle survived, so we have to accept it...
    if splat.dynamic {
        // dynamic always uses the original triangle
        polygon.n = 3;
        for (p, &i) in polygon.points.iter_mut().zip(e) {
            *p = vertex(i);
        }
    }
    let [r, g, b, a] = splat.color;
    let [s1, t1, s2, t2] = splat.tcrange;
    let mut corners = [Corner { v: [0.0; 3], tc: [0.0; 2], c: [0.0; 4] }; MAX_POINTS];
    for (corner, v) in corners.iter_mut().zip(&polygon.points[..polygon.n]) {
        // convert vertex positions to texcoords
        let temp = splat.projection.transform(v);
        // calculate distance fade from the projection origin
        let f = (a as f64 * (1.0 - (temp[0] as f64).abs()) * splat.intensity as f64) as f32;
        let f = if f >= 0.0 { if f < 1.0 { f } else { 1.0 } } else { 0.0 };
        *corner = Corner {
            v: *v,
            tc: [(temp[1] + 1.0) * 0.5 * (s2 - s1) + s1, (temp[2] + 1.0) * 0.5 * (t2 - t1) + t1],
            c: [r * f, g * f, b * f, 1.0],
        };
    }
    if splat.dynamic {
        spawn_triangle(decalsystem, splat, [&corners[0], &corners[1], &corners[2]], triangleindex, surfaceindex);
    } else {
        for i in 1..polygon.n - 1 {
            spawn_triangle(decalsystem, splat, [&corners[0], &corners[i], &corners[i + 1]], -1, surfaceindex);
        }
    }
}

unsafe fn accepts_decals(surface: &msurface_t, splat: &Splat) -> bool {
    let texture = surface.texture;
    !texture.is_null() && (*texture).currentmaterialflags & splat.skipmaterialflags == 0 && (*texture).surfaceflags & splat.skipsurfaceflags == 0
}

/// The decal on these triangles (from the model's BIH), each with its surface.
///
/// # Safety
/// `rs` has the model's arrays, the lists have `count` valid triangles and surfaces.
#[no_mangle]
pub unsafe extern "C" fn xrs_decals_splat_triangles(decalsystem: *mut decalsystem_t, rs: *const RSurface, splat: *const Splat, surfaces: *const msurface_t, count: c_int, triangles: *const c_int, triangle_surfaces: *const c_int) {
    for i in 0..count.max(0) as usize {
        let surfaceindex = *triangle_surfaces.add(i);
        if accepts_decals(&*surfaces.offset(surfaceindex as isize), &*splat) {
            splat_triangle(decalsystem, &*rs, &*splat, *triangles.add(i), surfaceindex);
        }
    }
}

/// The decal on all surfaces from `start` to `end` that touch the box from `mins` to `maxs` (or on all, if the model
/// is animated: their bounds are not up to date).
///
/// # Safety
/// `rs` has the model's arrays, `surfaces` are the model's.
#[no_mangle]
pub unsafe extern "C" fn xrs_decals_splat_surfaces(decalsystem: *mut decalsystem_t, rs: *const RSurface, splat: *const Splat, surfaces: *const msurface_t, start: c_int, end: c_int, mins: *const f32, maxs: *const f32) {
    let (splat, mins, maxs) = (&*splat, &*(mins as *const [f32; 3]), &*(maxs as *const [f32; 3]));
    for surfaceindex in start..end {
        let surface = &*surfaces.offset(surfaceindex as isize);
        // check cull box first because it rejects more than any other check
        if !splat.dynamic && !(0..3).all(|k| surface.mins[k] <= maxs[k] && surface.maxs[k] >= mins[k]) {
            continue;
        }
        if accepts_decals(surface, splat) {
            for i in 0..surface.num_triangles {
                splat_triangle(decalsystem, &*rs, splat, i + surface.num_firsttriangle, surfaceindex);
            }
        }
    }
}

/// The loop of `R_DrawModelDecals_FadeEntity`: ages the decals and removes the old ones.
///
/// # Safety
/// `decalsystem` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_decals_age(decalsystem: *mut decalsystem_t, frametime: f32, killsequence: c_uint, lifetime: f32) {
    let ds = &mut *decalsystem;
    let mut i = 0;
    while i < ds.numdecals as isize {
        let decal = ds.decals.offset(i);
        (*decal).lived += frametime;
        if killsequence > (*decal).decalsequence || (*decal).lived >= lifetime {
            ds.numdecals -= 1;
            // the last one takes its place, and is looked at next
            core::ptr::copy(ds.decals.add(ds.numdecals as usize), decal, 1);
        } else {
            i += 1;
        }
    }
}

/// what the vertices of an entity's decals depend on (xrs_decalview_t in gl_rmain.c)
#[repr(C)]
pub struct View {
    /// by surface, null: all visible
    pub surfacevisible: *const u8,
    pub origin: [f32; 3],
    /// how long decals stay before they start to fade, and how fast they fade
    pub time: f32,
    pub faderate: f32,
    pub fog: bool,
}

/// The loop of `R_DrawModelDecals_Entity`: vertex, texcoord and color arrays of the decals to draw. Returns how many
/// triangles these are.
///
/// # Safety
/// `decalsystem` valid, `rs` has the arrays of the same model.
#[no_mangle]
pub unsafe extern "C" fn xrs_decals_vertices(decalsystem: *const decalsystem_t, rs: *const RSurface, env: *const Env, view: *const View) -> c_int {
    let (ds, rs, env, view) = (&*decalsystem, &*rs, &*env, &*view);
    let (mut v3f, mut c4f, mut t2f) = (ds.vertex3f as *mut [[f32; 3]; 3], ds.color4f, ds.texcoord2f as *mut [[f32; 2]; 3]);
    let mut numtris = 0;
    let surfacevisible = view.surfacevisible;
    // w is always 1
    #[inline(always)]
    unsafe fn store_color(c: V, p: *mut f32) {
        c.store3(p);
        *p.add(3) = 1.0;
    }
    for i in 0..ds.numdecals.max(0) as usize {
        let decal = &*ds.decals.add(i);
        if decal.color4f[0][3] == 0.0 {
            continue;
        }
        if !surfacevisible.is_null() && *surfacevisible.offset(decal.surfaceindex as isize) == 0 {
            continue;
        }
        // skip backfaces
        if decal.triangleindex < 0 && view.origin[0] * decal.plane[0] + view.origin[1] * decal.plane[1] + view.origin[2] * decal.plane[2] < decal.plane[3] {
            continue;
        }
        // update vertex positions for animated models
        let vertices = if decal.triangleindex >= 0 && decal.triangleindex < rs.modelnumtriangles {
            let e = &*(rs.model.element3i.data.add(3 * decal.triangleindex as usize) as *const [c_int; 3]);
            let vertex = |k: usize| *(rs.model.vertex3f.data.offset(3 * e[k] as isize) as *const [f32; 3]);
            [vertex(0), vertex(1), vertex(2)]
        } else {
            decal.vertex3f
        };
        v3f.write(vertices);
        t2f.write(decal.texcoord2f);
        // update color values for fading decals
        let alpha = if decal.lived >= view.time { 1.0 - view.faderate * (decal.lived - view.time) } else { 1.0 };
        let colors = addr_of!(decal.color4f) as *const f32;
        for k in 0..3 {
            let mut c = V::load(colors.add(k * 4)) * V::splat(alpha);
            if view.fog {
                c = c * V::splat(fog_vertex(rs, env, &vertices[k]));
            }
            store_color(c, c4f.add(k * 4));
        }
        v3f = v3f.add(1);
        c4f = c4f.add(12);
        t2f = t2f.add(1);
        numtris += 1;
    }
    numtris
}
