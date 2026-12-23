// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), David Knapp (Cloudwalk)
// and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_draw.c (DrawQ_*) and engine/model_shared.c (Mod_Mesh_*) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Rectangles in the UI mesh: Mod_Mesh_GetTexture, Mod_Mesh_AddSurface, 4 x Mod_Mesh_IndexForVertex and
//! 2 x Mod_Mesh_AddTriangle as one step, with the same result.

use super::pics::{env, Pic, MAX_QPATH};
use crate::mesh::{c_uint, xrs_mesh_add_triangle, xrs_mesh_index_for_vertex};
use crate::sys::{model_t, msurface_t, texture_t};
use core::ffi::{c_char, c_int};

/// WALL | VERTEXCOLOR | ALPHAGEN_VERTEX | ALPHA | BLENDED | NOSHADOW (gl_draw.c checks it)
pub const MATERIALFLAGS_2D: c_int = 0x2800_5042;
/// DRAWFLAG_MASK
const DRAWFLAG_MASK: c_int = 0xff;

/// strcmp() == 0 for a texture's name and a picture's
#[inline(always)]
unsafe fn same_name(a: *const [c_char; 64], b: *const [c_char; MAX_QPATH]) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::*;
        for i in 0..4 {
            let x = _mm_loadu_si128((a as *const __m128i).add(i));
            let y = _mm_loadu_si128((b as *const __m128i).add(i));
            let differ = !_mm_movemask_epi8(_mm_cmpeq_epi8(x, y)) as u32 & 0xffff;
            let end = _mm_movemask_epi8(_mm_cmpeq_epi8(x, _mm_setzero_si128())) as u32;
            if differ | end != 0 {
                // equal if the first terminator comes before the first difference
                return end != 0 && end.trailing_zeros() < (differ | 0x10000).trailing_zeros();
            }
        }
        false
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        for i in 0..64 {
            if (*a)[i] != (*b)[i] {
                return false;
            }
            if (*a)[i] == 0 {
                return true;
            }
        }
        false
    }
}

/// Mod_Mesh_GetTexture for a 2D picture. `guess` is where it was found last time: textures are only ever appended to
/// the list, and only if there is no match, so there is one match at most and a guess that matches is the answer.
///
/// # Safety
/// `m` is a mesh model, `name` NUL-terminated.
#[inline(always)]
pub unsafe fn texture(m: *mut model_t, name: *const [c_char; MAX_QPATH], drawflags: c_int, texflags: c_int, guess: &mut c_int) -> *mut texture_t {
    if (*guess as u32) < (*m).num_textures as u32 {
        let t = (*m).data_textures.add(*guess as usize);
        if (*t).mesh_drawflag == drawflags & DRAWFLAG_MASK && (*t).mesh_defaulttexflags == texflags && (*t).mesh_defaultmaterialflags == MATERIALFLAGS_2D && same_name(&(*t).name, name) {
            return t;
        }
    }
    let t = (env().get_texture)(m, name as *const c_char, drawflags, texflags, MATERIALFLAGS_2D);
    *guess = t.offset_from((*m).data_textures) as c_int;
    t
}

/// The surface to draw `pic` into: the last one if it has the same texture, else a new one.
///
/// # Safety
/// `m` is a mesh model, `pic` valid.
#[inline(always)]
pub unsafe fn pic_surface(m: *mut model_t, pic: *mut Pic, drawflags: c_int, texflags: c_int) -> *mut msurface_t {
    let guesses = &mut (*pic).meshtexture;
    let slot = (drawflags & DRAWFLAG_MASK) as usize;
    let slot = if slot < guesses.len() { slot } else { 0 };
    let t = texture(m, &(*pic).name, drawflags, texflags, &mut guesses[slot]);
    surface(m, t)
}

/// Mod_Mesh_AddSurface, batching
///
/// # Safety
/// `tex` is one of the textures of the mesh model `m`.
#[inline(always)]
pub unsafe fn surface(m: *mut model_t, tex: *mut texture_t) -> *mut msurface_t {
    let n = (*m).num_surfaces;
    if n > 0 {
        let last = (*m).data_surfaces.add(n as usize - 1);
        if (*last).texture == tex {
            return last;
        }
    }
    (env().add_surface)(m, tex, true)
}

/// a corner of a rectangle
#[derive(Clone, Copy)]
pub struct Corner<'a> {
    pub x: f32,
    pub y: f32,
    pub s: f32,
    pub t: f32,
    pub color: &'a [f32; 4],
}

/// Adds the triangles 0 1 2 and 0 2 3, sharing vertices that are already in the surface.
///
/// # Safety
/// `surf` is the last surface of the mesh model `m`.
#[inline(always)]
pub unsafe fn quad(m: *mut model_t, surf: *mut msurface_t, z: f32, c: [Corner; 4]) {
    let sm = &mut (*m).surfmesh;
    if sm.max_vertices - sm.num_vertices < 4 || sm.max_triangles - sm.num_triangles < 2 {
        return quad_growing(m, surf, z, &c);
    }
    // the hash of mesh.rs with the normal 0 0 -1 every 2D vertex has
    let hashes: [f32; 4] = core::array::from_fn(|i| c[i].x * 2003.0 + c[i].y * 4001.0 + z * 7919.0 - 17.0);
    let mask = (sm.num_vertexhashsize - 1) as u32;
    let sf = &mut *surf;
    let first = sf.num_firstvertex;
    let (table, slots) = (sm.data_vertexhash, sm.data_vertexhashslot);
    let (vertex, normal, tc, lm, color) = (sm.data_vertex3f, sm.data_normal3f, sm.data_texcoordtexture2f, sm.data_texcoordlightmap2f, sm.data_lightmapcolor4f);
    let start = sm.num_vertices;
    let mut num = start;
    let mut empty = sf.num_vertices <= 0;
    let (mut mins, mut maxs) = (sf.mins, sf.maxs);
    let mut e = [0i32; 4];
    for i in 0..4 {
        let Corner { x, y, s, t, color: rgba } = c[i];
        let f = hashes[i];
        // what c_uint gives, without its checks where they can't matter
        let mut h = if f.abs() < 2147483648.0 { f.to_int_unchecked::<i32>() as u32 } else { c_uint(f) } & mask;
        e[i] = loop {
            let v = *table.add(h as usize);
            if v < 0 {
                // a new vertex
                let v = num;
                num += 1;
                if empty {
                    (mins, maxs, empty) = ([x, y, z], [x, y, z], false);
                } else {
                    for (k, p) in [x, y, z].into_iter().enumerate() {
                        mins[k] = if mins[k] > p { p } else { mins[k] };
                        maxs[k] = if maxs[k] < p { p } else { maxs[k] };
                    }
                }
                let n = v as usize;
                *table.add(h as usize) = v;
                *slots.add(n) = h as i32;
                *(vertex.add(n * 3) as *mut [f32; 3]) = [x, y, z];
                *(normal.add(n * 3) as *mut [f32; 3]) = [0.0, 0.0, -1.0];
                *(tc.add(n * 2) as *mut [f32; 2]) = [s, t];
                *(lm.add(n * 2) as *mut [f32; 2]) = [0.0, 0.0];
                *(color.add(n * 4) as *mut [f32; 4]) = *rgba;
                break v;
            }
            // vertices of earlier surfaces stay in the table
            if v >= first {
                let n = v as usize;
                if *(vertex.add(n * 3) as *const [f32; 3]) == [x, y, z]
                    && *(tc.add(n * 2) as *const [f32; 2]) == [s, t]
                    && *(color.add(n * 4) as *const [f32; 4]) == *rgba
                    && *(normal.add(n * 3) as *const [f32; 3]) == [0.0, 0.0, -1.0]
                    && *(lm.add(n * 2) as *const [f32; 2]) == [0.0, 0.0]
                {
                    break v;
                }
            }
            h = (h + 1) & mask;
        };
    }
    if num != start {
        sm.num_vertices = num;
        sf.num_vertices = num - first;
        (sf.mins, sf.maxs) = (mins, maxs);
    }
    let n = sm.num_triangles as usize * 3;
    let order = [e[0], e[1], e[2], e[0], e[2], e[3]];
    *(sm.data_element3i.add(n) as *mut [i32; 6]) = order;
    *(sm.data_element3s.add(n) as *mut [u16; 6]) = order.map(|v| v as u16);
    sm.num_triangles += 2;
    sf.num_triangles += 2;
}

/// `quad` when the arrays may have to grow
#[cold]
#[inline(never)]
unsafe fn quad_growing(m: *mut model_t, surf: *mut msurface_t, z: f32, c: &[Corner; 4]) {
    let e = c.map(|c| xrs_mesh_index_for_vertex(m, surf, c.x, c.y, z, 0.0, 0.0, -1.0, c.s, c.t, 0.0, 0.0, c.color[0], c.color[1], c.color[2], c.color[3]));
    xrs_mesh_add_triangle(m, surf, e[0], e[1], e[2]);
    xrs_mesh_add_triangle(m, surf, e[0], e[2], e[3]);
}
