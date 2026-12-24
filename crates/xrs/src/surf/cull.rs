// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rsurf.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! `R_CullBox` and `R_CullFrustum` with four planes at a time, exact for every input: the corner is chosen by the sign
//! bits of the plane as in the C, not by comparing. ([`crate::vis`] has the variant of the visible clusters.)

use crate::sys::{mplane_t, vec3_t};

/// the scalar test, for more planes than [`Planes`] holds
unsafe fn cull_scalar(planes: *const mplane_t, numplanes: usize, ignore: usize, mins: &vec3_t, maxs: &vec3_t) -> bool {
    (0..numplanes).filter(|&i| i != ignore).any(|i| {
        let p = &*planes.add(i);
        let nd = p.__bindgen_anon_1.__bindgen_anon_1;
        let c = |j: usize| nd.normal[j] * if p.signbits & (1 << j) != 0 { mins[j] } else { maxs[j] };
        c(0) + c(1) + c(2) < nd.dist
    })
}

#[cfg(target_arch = "x86_64")]
mod imp {
    use super::*;
    use core::arch::x86_64::*;

    /// eight planes side by side
    pub struct Planes {
        n: [[__m128; 3]; 2],
        d: [__m128; 2],
        /// all ones where the corner has the minimum of the box
        min: [[__m128; 3]; 2],
        /// how many of the two groups are used
        groups: usize,
        /// more planes than fit
        more: Option<(*const mplane_t, usize, usize)>,
    }

    impl Planes {
        /// `ignore`: a plane to leave out, `trippy`: r_trippy, which turns culling off
        ///
        /// # Safety
        /// `numplanes` planes, which must stay while this is used
        pub unsafe fn new(planes: *const mplane_t, numplanes: i32, ignore: usize, trippy: bool) -> Planes {
            let numplanes = if trippy { 0 } else { numplanes.max(0) as usize };
            // unused slots never cull anything: 0 < -1 is false
            let (mut n, mut d, mut min) = ([[0f32; 8]; 3], [-1f32; 8], [[0i32; 8]; 3]);
            let mut k = 0;
            for i in (0..numplanes).filter(|&i| i != ignore) {
                if k == 8 {
                    let zero = _mm_setzero_ps();
                    return Planes { n: [[zero; 3]; 2], d: [zero; 2], min: [[zero; 3]; 2], groups: 0, more: Some((planes, numplanes, ignore)) };
                }
                let p = &*planes.add(i);
                let nd = p.__bindgen_anon_1.__bindgen_anon_1;
                for j in 0..3 {
                    n[j][k] = nd.normal[j];
                    min[j][k] = if p.signbits & (1 << j) != 0 { -1 } else { 0 };
                }
                d[k] = nd.dist;
                k += 1;
            }
            let row = |a: &[f32; 8], g: usize| _mm_loadu_ps(a.as_ptr().add(g * 4));
            let mask = |a: &[i32; 8], g: usize| _mm_castsi128_ps(_mm_loadu_si128(a.as_ptr().add(g * 4) as *const __m128i));
            Planes {
                n: [0, 1].map(|g| [row(&n[0], g), row(&n[1], g), row(&n[2], g)]),
                d: [0, 1].map(|g| row(&d, g)),
                min: [0, 1].map(|g| [mask(&min[0], g), mask(&min[1], g), mask(&min[2], g)]),
                groups: k.div_ceil(4),
                more: None,
            }
        }

        /// whether the box is entirely behind one of the planes
        #[inline(always)]
        pub fn cull(&self, mins: &vec3_t, maxs: &vec3_t) -> bool {
            if let Some((planes, n, ignore)) = self.more {
                return unsafe { cull_scalar(planes, n, ignore, mins, maxs) };
            }
            unsafe {
                let lo: [__m128; 3] = [_mm_set1_ps(mins[0]), _mm_set1_ps(mins[1]), _mm_set1_ps(mins[2])];
                let hi: [__m128; 3] = [_mm_set1_ps(maxs[0]), _mm_set1_ps(maxs[1]), _mm_set1_ps(maxs[2])];
                for g in 0..self.groups.min(2) {
                    let c = |j: usize| _mm_mul_ps(self.n[g][j], _mm_or_ps(_mm_and_ps(self.min[g][j], lo[j]), _mm_andnot_ps(self.min[g][j], hi[j])));
                    if _mm_movemask_ps(_mm_cmplt_ps(_mm_add_ps(_mm_add_ps(c(0), c(1)), c(2)), self.d[g])) != 0 {
                        return true;
                    }
                }
            }
            false
        }
    }
}

#[cfg(not(target_arch = "x86_64"))]
mod imp {
    use super::*;

    pub struct Planes(*const mplane_t, usize, usize);

    impl Planes {
        /// # Safety
        /// `numplanes` planes, which must stay while this is used
        pub unsafe fn new(planes: *const mplane_t, numplanes: i32, ignore: usize, trippy: bool) -> Planes {
            Planes(planes, if trippy { 0 } else { numplanes.max(0) as usize }, ignore)
        }
        #[inline(always)]
        pub fn cull(&self, mins: &vec3_t, maxs: &vec3_t) -> bool {
            unsafe { cull_scalar(self.0, self.1, self.2, mins, maxs) }
        }
    }
}

pub use imp::Planes;

/// ignore no plane (`R_CullBox`)
pub const NONE: usize = usize::MAX;
/// the nearclip plane, which `R_CullFrustum` leaves out: it often culls portals when you are very close
pub const NEARCLIP: usize = 4;
