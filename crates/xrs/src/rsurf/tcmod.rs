// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c and engine/matrixlib.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! `R_tcMod_ApplyToMatrix`: the tcmods of q3 shaders that are a matrix for all vertices.

use super::simd::V;
use super::state::RSurface;
use super::wave::{self, c_int_from, floor};
use crate::matrix::Matrix4x4;
use crate::sys::q3shaderinfo_layer_tcmod_t;
use core::f64::consts::PI;
use core::ffi::c_int;
use core::ptr::addr_of;

const ENTITYTRANSLATE: c_int = 1;
const ROTATE: c_int = 2;
const SCALE: c_int = 3;
const SCROLL: c_int = 4;
const STRETCH: c_int = 5;
const TRANSFORM: c_int = 6;
const TURBULENT: c_int = 7;
const PAGE: c_int = 8;

/// Matrix4x4_Concat
#[inline]
pub(crate) fn concat(a: &Matrix4x4, b: &Matrix4x4) -> Matrix4x4 {
    let mut out = Matrix4x4 { m: [[0.0; 4]; 4] };
    // each row of the C is a sum of b's rows, scaled by the elements of a's row
    unsafe {
        let b = [V::load(b.m[0].as_ptr()), V::load(b.m[1].as_ptr()), V::load(b.m[2].as_ptr()), V::load(b.m[3].as_ptr())];
        for (out, a) in out.m.iter_mut().zip(&a.m) {
            (V::splat(a[0]) * b[0] + V::splat(a[1]) * b[1] + V::splat(a[2]) * b[2] + V::splat(a[3]) * b[3]).store(out.as_mut_ptr());
        }
    }
    out
}

/// scaled by x and y, then moved
fn scale_translate(sx: f32, sy: f32, sz: f32, x: f32, y: f32) -> Matrix4x4 {
    Matrix4x4 { m: [[sx, 0.0, 0.0, x], [0.0, sy, 0.0, y], [0.0, 0.0, sz, 0.0], [0.0, 0.0, 0.0, 1.0]] }
}

/// Matrix4x4_CreateRotate around z, with the C's products with 0 (they matter for angles that aren't finite)
fn rotate_z(angle: f64) -> Matrix4x4 {
    let angle = angle * (-PI / 180.0);
    let (c, s) = (angle.cos(), angle.sin());
    let (zero_c, zero_s) = (0.0 * (1.0 - c), 0.0 * s);
    let side = (0.0 + c) as f32;
    let m02 = (zero_c - zero_s) as f32;
    let m12 = (zero_c + zero_s) as f32;
    Matrix4x4 {
        m: [
            [side, (zero_c + s) as f32, m02, 0.0],
            [(zero_c - s) as f32, side, m12, 0.0],
            [m12, m02, (1.0 + c * 0.0) as f32, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    }
}

/// Adds a tcmod to a texture matrix. `base` is what a tcmod without effect is: the identity, or the slow movement of
/// water.
///
/// # Safety
/// All pointers valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_rsurf_tcmod(rs: *const RSurface, texmatrix: *mut Matrix4x4, tcmod: *const q3shaderinfo_layer_tcmod_t, base: *const Matrix4x4) {
    let (rs, t) = (&*rs, &*tcmod);
    let p = &t.parms;
    let time = rs.shadertime;
    let matrix = match *(addr_of!(t.tcmod) as *const c_int) {
        // this is used in Q3 to allow the gamecode to control texcoord
        // scrolling on the entity, which is not supported in darkplaces yet.
        ENTITYTRANSLATE => scale_translate(1.0, 1.0, 1.0, 0.0, 0.0),
        ROTATE => {
            let there = concat(&scale_translate(1.0, 1.0, 1.0, 0.5, 0.5), &rotate_z(p[0] as f64 * time));
            concat(&there, &scale_translate(1.0, 1.0, 1.0, -0.5, -0.5))
        }
        SCALE => scale_translate(p[0], p[1], 1.0, 0.0, 0.0),
        SCROLL => {
            // this particular tcmod is a "bug for bug" compatible one with regards to
            // Quake3, the wrapping is unnecessary with our shadetime fix but quake3
            // specifically did the wrapping and so we must mimic that...
            let wrapped = |speed: f32| {
                let offset = (speed as f64 * time) as f32 as f64;
                (offset - floor(offset)) as f32
            };
            scale_translate(1.0, 1.0, 1.0, wrapped(p[0]), wrapped(p[1]))
        }
        PAGE => {
            // poor man's animmap (to store animations into a single file, useful for HTTP downloaded textures)
            let (w, h) = (c_int_from(p[0] as f64), c_int_from(p[1] as f64));
            let f = (time / (p[2] * w as f32 * h as f32) as f64) as f32 as f64;
            let f = (f - floor(f)) as f32;
            let index = c_int_from(floor((f * w as f32 * h as f32) as f64));
            // the C dies of a division by 0 without columns
            let (column, row) = if w == 0 { (0, 0) } else { (index.wrapping_rem(w), index.wrapping_div(w)) };
            scale_translate(1.0, 1.0, 1.0, column as f32 / p[0], row as f32 / p[1])
        }
        STRETCH => {
            let f = 1.0 / wave::evaluate(rs, t.wavefunc, &t.waveparms);
            scale_translate(f, f, f, 0.5 * (1.0 - f), (0.5 * (1.0 - f) as f64) as f32)
        }
        TRANSFORM => Matrix4x4 { m: [[p[0], p[2], 0.0, p[4]], [p[1], p[3], 0.0, p[5]], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] },
        // this is handled in texcoord.rs, per vertex
        TURBULENT => scale_translate(1.0, 1.0, 1.0, 0.0, 0.0),
        _ => *base,
    };
    *texmatrix = concat(&matrix, &*texmatrix);
}
