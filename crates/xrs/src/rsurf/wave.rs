// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c and engine/fractalnoise.c (noise4f) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The wave functions of q3 shaders, and the noise of deformvertexes normal.

use super::state::{Env, RSurface};
use core::ffi::c_int;
use core::f64::consts::PI;

const INVERSESAWTOOTH: c_int = 1;
const SAWTOOTH: c_int = 3;
const SIN: c_int = 4;
const SQUARE: c_int = 5;
const TRIANGLE: c_int = 6;
/// the bits above say which of the entity's four userwavefunc_param scales the wave (0: none)
const USER_SHIFT: c_int = 8;

/// floor() without a call into the C library (SSE2 has no instruction for it)
#[inline(always)]
pub fn floor(x: f64) -> f64 {
    #[cfg(target_arch = "x86_64")]
    {
        // from 2^52 on every double is whole; also leaves NaN alone
        if x.abs() < 4503599627370496.0 {
            // Safety: just checked that it fits
            let t = unsafe { x.to_int_unchecked::<i64>() } as f64;
            let t = if t > x { t - 1.0 } else { t };
            return t.copysign(x);
        }
        x
    }
    #[cfg(not(target_arch = "x86_64"))]
    x.floor()
}

/// `(int)x` as the engine's C compiles it: on x86-64 what doesn't fit (or is NaN) gives INT_MIN
#[inline(always)]
pub fn c_int_from(x: f64) -> c_int {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use core::arch::x86_64::*;
        _mm_cvttsd_si32(_mm_set_sd(x))
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        x as c_int
    }
}

#[inline(always)]
fn user_param(rs: &RSurface, func: c_int) -> f32 {
    rs.userwavefunc_param[((func >> USER_SHIFT) - 1).clamp(0, 3) as usize]
}

/// `R_TestQ3WaveFunc`: whether the wave does anything
#[inline]
pub fn test(rs: &RSurface, func: c_int, parms: &[f32; 4]) -> bool {
    !(parms[0] == 0.0 && parms[1] == 0.0) && !((func >> USER_SHIFT) != 0 && user_param(rs, func) == 0.0)
}

/// `R_EvaluateQ3WaveFunc`: parms are base, amplitude, phase and frequency
#[inline]
pub fn evaluate(rs: &RSurface, func: c_int, parms: &[f32; 4]) -> f32 {
    let mut index = parms[2] as f64 + rs.shadertime * parms[3] as f64;
    index -= floor(index);
    let mut f = match func & ((1 << USER_SHIFT) - 1) {
        SIN => (index * PI * 2.0).sin(),
        SQUARE => {
            if index < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        SAWTOOTH => index,
        INVERSESAWTOOTH => 1.0 - index,
        TRIANGLE => {
            index *= 4.0;
            let f = index - floor(index);
            if index < 1.0 {
                f
            } else if index < 2.0 {
                1.0 - f
            } else if index < 3.0 {
                -f
            } else {
                -(1.0 - f)
            }
        }
        // none and noise
        _ => 0.0,
    };
    f = parms[0] as f64 + parms[1] as f64 * f;
    if (func >> USER_SHIFT) != 0 {
        f *= user_param(rs, func) as f64;
    }
    f as f32
}

struct NoiseTables {
    /// values from -1 to 1
    noise: [f32; 256],
    /// scrambles the lattice coordinates, all from 0 to 255
    r: [c_int; 256],
}
static mut TABLES: NoiseTables = NoiseTables { noise: [0.0; 256], r: [0; 256] };

/// the lattice cell of a coordinate, the next one, and how far away (to blend) each of the two is
#[inline(always)]
fn lattice(x: f32) -> ([usize; 2], [f32; 2]) {
    let x = x as f64;
    let down = floor(x);
    let frac = (x - down) as f32;
    let index = (c_int_from(down) & 255) as usize;
    ([index, (index + 1) & 255], [1.0 - frac, frac])
}

/// `noise4f` at x, 98 + x and 196 + x, which deformvertexes normal uses for the three components: these share the
/// lookups for y, z and w.
///
/// # Safety
/// `env` valid. Only one thread may use this.
#[inline]
pub unsafe fn noise4f_xyz(env: &Env, x: f32, y: f32, z: f32, w: f32) -> [f32; 3] {
    let t = &mut *core::ptr::addr_of_mut!(TABLES);
    if t.noise[0] == 0.0 {
        (env.noise_tables)(t.noise.as_mut_ptr(), t.r.as_mut_ptr());
    }
    let t = &*t;
    let scramble = |i: usize| (t.r[i & 255] & 255) as usize;
    let (iy, fy) = lattice(y);
    let (iz, fz) = lattice(z);
    let (iw, fw) = lattice(w);
    // [w][z][y], all to be combined with x
    let mut cell = [[[0; 2]; 2]; 2];
    for (cell, w) in cell.iter_mut().zip(iw) {
        let rw = scramble(w);
        for (cell, z) in cell.iter_mut().zip(iz) {
            let rz = scramble(rw ^ z);
            *cell = [scramble(rz ^ iy[0]), scramble(rz ^ iy[1])];
        }
    }
    let mut out = [0.0; 3];
    for (out, x) in out.iter_mut().zip([x, 98.0 + x, 196.0 + x]) {
        let (ix, fx) = lattice(x);
        let along_x = |c: usize| fx[0] * t.noise[(c ^ ix[0]) & 255] + fx[1] * t.noise[(c ^ ix[1]) & 255];
        let along_y = |c: &[usize; 2]| fy[0] * along_x(c[0]) + fy[1] * along_x(c[1]);
        let along_z = |c: &[[usize; 2]; 2]| fz[0] * along_y(&c[0]) + fz[1] * along_y(&c[1]);
        *out = fw[0] * along_z(&cell[0]) + fw[1] * along_z(&cell[1]);
    }
    out
}
