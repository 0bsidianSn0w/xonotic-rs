// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_shared.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! `Mod_ShadowMesh_*`: triangles whose vertices are shared if they are at the same place, for the shadow maps of
//! lights that don't move and for the physics library.

use super::env::{same, Env, SOLID};
use crate::sys::{model_t, shadowmesh_t};
use crate::v4::V4;
use core::ffi::c_int;

/// SHADOWMESHVERTEXHASH
const HASHSIZE: u32 = 1024;

/// C's conversion of a float to an unsigned int: by way of 64 bits
#[inline(always)]
pub fn c_uint(f: f32) -> u32 {
    if f.abs() < 9.2e18 {
        f as i64 as u32
    } else {
        0
    }
}

/// `Mod_ShadowMesh_AddVertex`: the number of the vertex at `v`, a new one if there is none
#[inline(always)]
unsafe fn add_vertex(mesh: &mut shadowmesh_t, v: [f32; 3]) -> c_int {
    let vertices = mesh.vertex3f as *mut [f32; 3];
    // this uses prime numbers intentionally
    let slot = mesh.vertexhashtable.add((c_uint(v[0] * 2003.0 + v[1] * 4001.0 + v[2] * 7919.0) % HASHSIZE) as usize);
    let mut entry = *slot;
    while !entry.is_null() {
        let i = entry.offset_from(mesh.vertexhashentries);
        // not equal if one is NaN, so there is a new vertex each time
        if *vertices.offset(i) == v {
            return i as c_int;
        }
        entry = (*entry).next;
    }
    let i = mesh.numverts;
    mesh.numverts += 1;
    entry = mesh.vertexhashentries.offset(i as isize);
    (*entry).next = *slot;
    *slot = entry;
    *vertices.offset(i as isize) = v;
    i
}

/// `Mod_ShadowMesh_AddVertex`
/// # Safety
/// A mesh that is being built and has room for one more vertex, 3 floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_shadowmesh_addvertex(mesh: *mut shadowmesh_t, v: *const [f32; 3]) -> c_int {
    add_vertex(&mut *mesh, *v)
}

unsafe fn add_mesh(env: &Env, mesh: *mut shadowmesh_t, vertex3f: *const f32, count: c_int, elements: *const c_int) {
    if count > 0 {
        let mesh = &mut *mesh;
        let size = (env.memsize)(mesh.element3i as *mut _);
        let vertices = vertex3f as *const [f32; 3];
        for i in 0..count as usize {
            let at = mesh.numtriangles as isize * 3;
            if (at as usize + 2) * 4 + 1 >= size {
                // FIXME: we didn't allocate enough space for all the tris, see R_Mod_CompileShadowMap
                (env.print)(c"^3Mod_ShadowMesh_AddMesh: insufficient memory allocated!\n".as_ptr());
                return;
            }
            let e = *(elements as *const [c_int; 3]).add(i);
            let out = mesh.element3i.offset(at) as *mut [c_int; 3];
            *out = e.map(|e| add_vertex(mesh, *vertices.offset(e as isize)));
            mesh.numtriangles += 1;
        }
    }
    // the triangle calculation can take a while, so let's do a keepalive here
    (env.keepalive)(false);
}

/// `Mod_ShadowMesh_AddMesh`
/// # Safety
/// `env` as the engine sets it up, a mesh that is being built, `count` triangles.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_shadowmesh_addmesh(env: *const Env, mesh: *mut shadowmesh_t, vertex3f: *const f32, count: c_int, elements: *const c_int) {
    add_mesh(&*env, mesh, vertex3f, count, elements);
}

/// `Mod_ShadowMesh_CalcBBox`
/// # Safety
/// A mesh; any of the outputs may be null.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_shadowmesh_bounds(mesh: *const shadowmesh_t, mins: *mut [f32; 3], maxs: *mut [f32; 3], center: *mut [f32; 3], radius: *mut f32) {
    let v = (*mesh).vertex3f as *const f32;
    let count = (*mesh).numverts.max(0) as usize;
    let mut lo = if v.is_null() { V4::load3([0f32; 3].as_ptr()) } else { V4::load3(v) };
    let mut hi = lo;
    for i in 0..count {
        let p = V4::load3(v.add(i * 3));
        lo = p.min(lo);
        hi = p.max(hi);
    }
    // calculate center and radius
    let (lo, hi) = (lo.xyz(), hi.xyz());
    let middle = [0, 1, 2].map(|i| (lo[i] + hi[i]) * 0.5);
    let c = V4::load3(middle.as_ptr());
    let mut radius2 = 0.0;
    for i in 0..count {
        let d = V4::load3(v.add(i * 3)) - c;
        let dist2 = d.dot(d);
        if radius2 < dist2 {
            radius2 = dist2;
        }
    }
    for (out, value) in [(mins, lo), (maxs, hi), (center, middle)] {
        if !out.is_null() {
            *out = value;
        }
    }
    if !radius.is_null() {
        *radius = radius2.sqrt();
    }
}

/// `Mod_CreateCollisionMesh`: a single mesh of everything solid, for the physics engine. A surface with the texture
/// "collision" or "collisionconvex" replaces all others.
///
/// # Safety
/// `env` as the engine sets it up, a model with surfaces.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_collisionmesh(env: *const Env, model: *mut model_t) {
    let env = &*env;
    let m = &mut *model;
    let mut mempool = m.mempool;
    if mempool.is_null() && !m.brush.parentmodel.is_null() {
        mempool = (*m.brush.parentmodel).mempool;
    }
    let (first, end) = (m.submodelsurfaces_start as isize, m.submodelsurfaces_end as isize);
    let mut single = None;
    let mut triangles: c_int = 0;
    for i in first..end {
        let surface = &*m.data_surfaces.offset(i);
        let Some(texture) = surface.texture.as_ref() else { continue };
        if same(texture.name.as_ptr(), c"collision".as_ptr()) || same(texture.name.as_ptr(), c"collisionconvex".as_ptr()) {
            triangles = surface.num_triangles;
            single = Some(i);
            break;
        }
        if texture.supercontents & SOLID != 0 {
            triangles = triangles.wrapping_add(surface.num_triangles);
        }
    }
    let mesh = (env.shadowmesh_begin)(mempool, triangles.wrapping_mul(3), triangles);
    m.brush.collisionmesh = mesh;
    for i in single.map_or(first..end, |i| i..i + 1) {
        let surface = &*m.data_surfaces.offset(i);
        if single.is_some() || surface.texture.as_ref().is_some_and(|t| t.supercontents & SOLID != 0) {
            add_mesh(env, mesh, m.surfmesh.data_vertex3f, surface.num_triangles, m.surfmesh.data_element3i.wrapping_offset(3 * surface.num_firsttriangle as isize));
        }
    }
    m.brush.collisionmesh = (env.shadowmesh_finish)(mesh, false);
}
