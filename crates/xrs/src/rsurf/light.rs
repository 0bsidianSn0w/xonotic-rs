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

//! Vertex colours of q1bsp surfaces from their lightstyles, and fog at a vertex.

use super::state::{Env, RSurface};
use crate::sys::msurface_t;
use core::ffi::c_int;

/// The lightmap colour of every vertex of the surfaces, with the current lightstyle values, 4 floats each.
///
/// # Safety
/// The surfaces have lightmaps (or none, then they are black) and their vertices have `offsets` into them.
pub unsafe fn lightmap_colors(env: &Env, offsets: *const c_int, surfaces: &[*const msurface_t], mut color4f: *mut f32) {
    let light = |sum: c_int| (sum >> 7).min(255) as f32 * (1.0 / 255.0);
    for &surface in surfaces {
        let surface = &*surface;
        let count = surface.num_vertices.max(0) as usize;
        let mut next = |c: [f32; 4]| {
            (color4f as *mut [f32; 4]).write(c);
            color4f = color4f.add(4);
        };
        // the C only looks for a lightmap on the batch's first surface
        let info = surface.lightmapinfo;
        if info.is_null() || (*info).samples.is_null() {
            for _ in 0..count {
                next([0.0, 0.0, 0.0, 1.0]);
            }
            continue;
        }
        let info = &*info;
        // up to four lightmaps one after the other, 255 ends the list
        let styles = 1 + info.styles[1..].iter().take_while(|&&s| s != 255).count();
        let mut scale = [0; 4];
        for (scale, &style) in scale.iter_mut().zip(&info.styles[..styles]) {
            *scale = *env.lightstylevalue.add(style as usize) as c_int;
        }
        let size3 = (((info.extents[0] >> 4) + 1) * ((info.extents[1] >> 4) + 1) * 3) as isize;
        let offsets = offsets.offset(surface.num_firstvertex as isize);
        for j in 0..count {
            let mut lm = info.samples.offset(*offsets.add(j) as isize) as *const u8;
            let mut c = [0; 3];
            for &scale in &scale[..styles] {
                for (k, c) in c.iter_mut().enumerate() {
                    *c += *lm.add(k) as c_int * scale;
                }
                lm = lm.wrapping_offset(size3);
            }
            next([light(c[0]), light(c[1]), light(c[2]), 1.0]);
        }
    }
}

/// the low 32 bits of a double cut to a whole number, `(unsigned int)f` as the engine's C compiles it
#[inline(always)]
fn c_uint(f: f64) -> u32 {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use core::arch::x86_64::*;
        _mm_cvttsd_si64(_mm_set_sd(f)) as u32
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        f as u32
    }
}

/// how much of the light at `v` (in the space of the entity being drawn) gets through the fog
#[inline]
pub unsafe fn fog_vertex(rs: &RSurface, env: &Env, v: &[f32; 3]) -> f32 {
    // this code is identical to the USEFOGINSIDE/USEFOGOUTSIDE code in the shader
    let view = rs.fogplaneviewdist;
    let vertex = super::simd::dot(&[rs.fogplane[0], rs.fogplane[1], rs.fogplane[2]], v) + rs.fogplane[3];
    // the macros of the C, which say what happens to a NaN
    let min = |a: f32, b: f32| if a < b { a } else { b };
    let below = min(0.0, vertex);
    let fogfrac = if *env.fogplaneviewabove {
        below / (vertex - view) * min(1.0, below * rs.fogheightfade)
    } else {
        let above = if 0.0 > vertex { 0.0 } else { vertex };
        view / (view - above) * min(1.0, (below + view) * rs.fogheightfade)
    };
    let d = super::simd::sub(&rs.localvieworigin, v);
    let distance = (super::simd::dot(&d, &d) as f64).sqrt();
    let index = c_uint(distance * fogfrac as f64 * rs.fogmasktabledistmultiplier as f64);
    *env.fogmasktable.add(index.min(1023) as usize)
}

/// `RSurf_FogVertex`
///
/// # Safety
/// `rs` and `env` valid, `v` 3 floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_rsurf_fogvertex(rs: *const RSurface, env: *const Env, v: *const f32) -> f32 {
    fog_vertex(&*rs, &*env, &*(v as *const [f32; 3]))
}
