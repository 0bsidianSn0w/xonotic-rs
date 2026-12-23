// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Texture coordinates that are computed per vertex: tcgen and tcmod turb of q3 shaders.

use super::state::RSurface;
use crate::meshbuild::simd::{dot, normalize, scale, sub, F4};
use crate::sys::texture_shaderpass_t;
use core::f64::consts::PI;
use core::ffi::c_int;
use core::ptr::addr_of;

pub const ENVIRONMENT: c_int = 2;
pub const LIGHTMAP: c_int = 3;
pub const VECTOR: c_int = 4;
pub const TURBULENT: c_int = 7;

/// the pass's tcgen, as a number: a shader could in theory have one that isn't in the enum
#[inline(always)]
pub unsafe fn tcgen(pass: *const texture_shaderpass_t) -> c_int {
    *(addr_of!((*pass).tcgen.tcgen) as *const c_int)
}
#[inline(always)]
pub unsafe fn first_tcmod(pass: *const texture_shaderpass_t) -> c_int {
    *(addr_of!((*pass).tcmods[0].tcmod) as *const c_int)
}

/// # Safety
/// The batch's vertices were copied, with all arrays that the pass's tcgen and tcmod need.
pub unsafe fn generate(rs: &RSurface, pass: *const texture_shaderpass_t, count: usize) {
    let vertex = |j: usize| &*(rs.batch.vertex3f.data.add(j * 3) as *const [f32; 3]);
    match tcgen(pass) {
        LIGHTMAP => {
            if !rs.batch.texcoordlightmap2f.data.is_null() {
                core::ptr::copy_nonoverlapping(rs.batch.texcoordlightmap2f.data, rs.batch.texcoordtexture2f.data, count * 2);
            }
        }
        VECTOR => {
            let p = &(*pass).tcgen.parms;
            let out = rs.batch.texcoordtexture2f.data;
            for j in 0..count {
                let v = vertex(j);
                *out.add(j * 2) = v[0] * p[0] + v[1] * p[1] + v[2] * p[2];
                *out.add(j * 2 + 1) = v[0] * p[3] + v[1] * p[4] + v[2] * p[5];
            }
        }
        ENVIRONMENT => {
            // make environment reflections using a spheremap
            // (the C gets another new array for them)
            environment(rs, count, rs.batch.texcoordtexture2f.data);
        }
        _ => {}
    }
    // the only tcmod that needs software vertex processing is turbulent, so
    // check for it here and apply the changes if needed
    // and we only support that as the first one
    // (handling a mixture of turbulent and other tcmods would be problematic
    //  without punting it entirely to a software path)
    if first_tcmod(pass) == TURBULENT {
        let p = &(*pass).tcmods[0].parms;
        let amplitude = p[1] as f64;
        let phase = (p[2] as f64 + rs.shadertime * p[3] as f64) as f32 as f64;
        let wave = |x: f32| amplitude * ((x as f64 * 1.0 / 1024.0 + phase) * PI * 2.0).sin();
        let out = rs.batch.texcoordtexture2f.data;
        for j in 0..count {
            let v = &*(rs.batch.vertex3f.data.add(j * 3) as *const [f32; 3]);
            let tc = out.add(j * 2);
            *tc = (*tc as f64 + wave(v[0] + v[2])) as f32;
            *tc.add(1) = (*tc.add(1) as f64 + wave(v[1])) as f32;
        }
    }
}

/// Identical to Q3A's method, but executed in worldspace so carried models can be shiny too. Four vertices at a time.
unsafe fn environment(rs: &RSurface, count: usize, out: *mut f32) {
    let m = &rs.matrix.m;
    let splat3 = |v: &[f32]| [F4::splat(v[0]), F4::splat(v[1]), F4::splat(v[2])];
    let (r0, r1, r2) = (splat3(&m[0]), splat3(&m[1]), splat3(&m[2]));
    let vieworigin = splat3(&rs.localvieworigin);
    let (half, two) = (F4::splat(0.5), F4::splat(2.0));
    let four = |vertex: *const f32, normal: *const f32| {
        let (v, n) = (F4::load3(vertex), F4::load3(normal));
        let viewer = sub(vieworigin, v);
        let d = dot(n, viewer);
        // note: this is proportinal to viewer, so we can normalize later
        let reflected = sub(scale(scale(n, two), d), viewer);
        let world = normalize([dot(reflected, r0), dot(reflected, r1), dot(reflected, r2)]);
        // note: this sphere map only uses world x and z!
        // so positive and negative y will LOOK THE SAME.
        // (the C adds these in double. The components are at most about 1, and then a float sum is the same: the
        // double sum is exact, unless the component is so small that both give 0.5)
        let s: [f32; 4] = core::mem::transmute(half.add(half.mul(world[1])));
        let t: [f32; 4] = core::mem::transmute(half.sub(half.mul(world[2])));
        [s[0], t[0], s[1], t[1], s[2], t[2], s[3], t[3]]
    };
    let (vertex, normal) = (rs.batch.vertex3f.data, rs.batch.normal3f.data);
    let mut j = 0;
    while j + 4 <= count {
        (out.add(j * 2) as *mut [f32; 8]).write(four(vertex.add(j * 3), normal.add(j * 3)));
        j += 4;
    }
    let rest = count - j;
    if rest > 0 {
        let (mut v, mut n) = ([0.0; 12], [0.0; 12]);
        core::ptr::copy_nonoverlapping(vertex.add(j * 3), v.as_mut_ptr(), rest * 3);
        core::ptr::copy_nonoverlapping(normal.add(j * 3), n.as_mut_ptr(), rest * 3);
        let st = four(v.as_ptr(), n.as_ptr());
        core::ptr::copy_nonoverlapping(st.as_ptr(), out.add(j * 2), rest * 2);
    }
}
