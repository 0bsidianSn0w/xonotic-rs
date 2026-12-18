// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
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

//! Dynamic meshes (text, HUD, CSQC polygons, lightning beams): vertex welding and triangles (replaces
//! Mod_Mesh_IndexForVertex and Mod_Mesh_AddTriangle in engine/model_shared.c). Exact: same growth, same hash
//! (with gcc's float to unsigned conversion: a 64-bit truncation keeping the low 32 bits), same probing.

use crate::sys::{model_t, msurface_t};
use std::ffi::c_void;

extern "C" {
    /// Mem_Realloc(pool, data, size) of the engine (the part past the old size is zeroed)
    fn xrs_mem_realloc(pool: *mut c_void, data: *mut c_void, size: usize) -> *mut c_void;
}

/// `(unsigned int)f` as the engine's C compiles it on this CPU. x86-64 (cvttss2siq, low 32 bits): out of range
/// and NaN give 0. Elsewhere (arm64 fcvtzu) it saturates, negatives and NaN give 0, which is Rust's `as`.
#[cfg(not(target_arch = "x86_64"))]
#[inline]
pub fn c_uint(f: f32) -> u32 {
    f as u32
}
#[cfg(target_arch = "x86_64")]
#[inline]
pub fn c_uint(f: f32) -> u32 {
    if f.is_nan() || f >= 9223372036854775808.0 || f < -9223372036854775808.0 {
        0
    } else {
        (f as i64) as u32
    }
}

#[inline]
fn hash(x: f32, y: f32, z: f32, nx: f32, ny: f32, nz: f32) -> u32 {
    // left to right in float, as the C (no contraction)
    c_uint(x * 2003.0 + y * 4001.0 + z * 7919.0 + nx * 4097.0 + ny * 257.0 + nz * 17.0)
}

unsafe fn grow<T>(pool: *mut c_void, p: *mut T, n: usize) -> *mut T {
    xrs_mem_realloc(pool, p as *mut c_void, n * std::mem::size_of::<T>()) as *mut T
}

/// `Mod_Mesh_IndexForVertex`: the index of an identical vertex of this surface, or of a new one.
///
/// # Safety
/// As the C: `mod_` is a mesh model, `surf` one of its surfaces.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_mesh_index_for_vertex(
    mod_: *mut model_t, surf: *mut msurface_t, x: f32, y: f32, z: f32, nx: f32, ny: f32, nz: f32, s: f32, t: f32, u: f32,
    v: f32, r: f32, g: f32, b: f32, a: f32,
) -> i32 {
    let m = &mut (*mod_).surfmesh;
    if m.max_vertices == m.num_vertices {
        let pool = (*mod_).mempool as *mut c_void;
        m.max_vertices = (m.num_vertices * 2).max(256);
        let n = m.max_vertices as usize;
        m.data_vertex3f = grow(pool, m.data_vertex3f, n * 3);
        m.data_svector3f = grow(pool, m.data_svector3f, n * 3);
        m.data_tvector3f = grow(pool, m.data_tvector3f, n * 3);
        m.data_normal3f = grow(pool, m.data_normal3f, n * 3);
        m.data_texcoordtexture2f = grow(pool, m.data_texcoordtexture2f, n * 2);
        m.data_texcoordlightmap2f = grow(pool, m.data_texcoordlightmap2f, n * 2);
        m.data_lightmapcolor4f = grow(pool, m.data_lightmapcolor4f, n * 4);
        // rebuild the hash table: 4x the vertices, rounded down to a power of two
        let mut hs = 4 * m.max_vertices;
        hs &= !(hs - 1);
        m.num_vertexhashsize = hs;
        m.data_vertexhash = grow(pool, m.data_vertexhash, hs as usize);
        std::ptr::write_bytes(m.data_vertexhash, 0xff, hs as usize);
        m.data_vertexhashslot = grow(pool, m.data_vertexhashslot, n);
        std::ptr::write_bytes(m.data_vertexhashslot, 0xff, n);
        let mask = (hs - 1) as u32;
        // only the latest surface's vertices need hashing
        let first = if surf.is_null() { 0 } else { (*surf).num_firstvertex };
        for vnum in first..m.num_vertices {
            let p = m.data_vertex3f.add(vnum as usize * 3);
            let q = m.data_normal3f.add(vnum as usize * 3);
            let mut h = hash(*p, *p.add(1), *p.add(2), *q, *q.add(1), *q.add(2)) & mask;
            while *m.data_vertexhash.add(h as usize) >= 0 {
                h = (h + 1) & mask;
            }
            *m.data_vertexhash.add(h as usize) = vnum;
            *m.data_vertexhashslot.add(vnum as usize) = h as i32;
        }
    }
    let mask = (m.num_vertexhashsize - 1) as u32;
    let sf = &mut *surf;
    let mut h = hash(x, y, z, nx, ny, nz) & mask;
    // an identical vertex within the same surface
    loop {
        let vnum = *m.data_vertexhash.add(h as usize);
        if vnum < 0 {
            break;
        }
        if vnum >= sf.num_firstvertex {
            let i = vnum as usize;
            let p = m.data_vertex3f.add(i * 3);
            let q = m.data_normal3f.add(i * 3);
            let tc = m.data_texcoordtexture2f.add(i * 2);
            let lm = m.data_texcoordlightmap2f.add(i * 2);
            let c = m.data_lightmapcolor4f.add(i * 4);
            if *p == x && *p.add(1) == y && *p.add(2) == z && *q == nx && *q.add(1) == ny && *q.add(2) == nz
                && *tc == s && *tc.add(1) == t && *lm == u && *lm.add(1) == v
                && *c == r && *c.add(1) == g && *c.add(2) == b && *c.add(3) == a
            {
                return vnum;
            }
        }
        h = (h + 1) & mask;
    }
    // a new vertex
    let vnum = m.num_vertices;
    m.num_vertices += 1;
    if sf.num_vertices > 0 {
        if sf.mins[0] > x { sf.mins[0] = x; }
        if sf.mins[1] > y { sf.mins[1] = y; }
        if sf.mins[2] > z { sf.mins[2] = z; }
        if sf.maxs[0] < x { sf.maxs[0] = x; }
        if sf.maxs[1] < y { sf.maxs[1] = y; }
        if sf.maxs[2] < z { sf.maxs[2] = z; }
    } else {
        sf.mins = [x, y, z];
        sf.maxs = [x, y, z];
    }
    sf.num_vertices = m.num_vertices - sf.num_firstvertex;
    let i = vnum as usize;
    *m.data_vertexhash.add(h as usize) = vnum;
    *m.data_vertexhashslot.add(i) = h as i32;
    let p = m.data_vertex3f.add(i * 3);
    *p = x;
    *p.add(1) = y;
    *p.add(2) = z;
    let q = m.data_normal3f.add(i * 3);
    *q = nx;
    *q.add(1) = ny;
    *q.add(2) = nz;
    let tc = m.data_texcoordtexture2f.add(i * 2);
    *tc = s;
    *tc.add(1) = t;
    let lm = m.data_texcoordlightmap2f.add(i * 2);
    *lm = u;
    *lm.add(1) = v;
    let c = m.data_lightmapcolor4f.add(i * 4);
    *c = r;
    *c.add(1) = g;
    *c.add(2) = b;
    *c.add(3) = a;
    vnum
}

/// `Mod_Mesh_AddTriangle`
///
/// # Safety
/// As the C.
#[no_mangle]
pub unsafe extern "C" fn xrs_mesh_add_triangle(mod_: *mut model_t, surf: *mut msurface_t, e0: i32, e1: i32, e2: i32) {
    let m = &mut (*mod_).surfmesh;
    if m.max_triangles == m.num_triangles {
        let pool = (*mod_).mempool as *mut c_void;
        m.max_triangles = 2 * m.num_triangles.max(128);
        let n = m.max_triangles as usize * 3;
        m.data_element3s = grow(pool, m.data_element3s, n);
        m.data_element3i = grow(pool, m.data_element3i, n);
    }
    let i = m.num_triangles as usize * 3;
    // (unsigned short) of an int: its low 16 bits, as Rust's `as u16`
    *m.data_element3s.add(i) = e0 as u16;
    *m.data_element3s.add(i + 1) = e1 as u16;
    *m.data_element3s.add(i + 2) = e2 as u16;
    *m.data_element3i.add(i) = e0;
    *m.data_element3i.add(i + 1) = e1;
    *m.data_element3i.add(i + 2) = e2;
    m.num_triangles += 1;
    (*surf).num_triangles += 1;
}
