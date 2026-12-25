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
//! Textures that are computed when the renderer starts or the fog changes.

use crate::v4::c_int as c_int_f32;
use core::ffi::c_int;

/// width of the cube map that normalizes a vector
const NORMSIZE: usize = 64;
/// entries of `r_refdef.fogmasktable`, and the pixels of its texture
const FOGMASKTABLEWIDTH: usize = 1024;
const FOGWIDTH: usize = 256;

type Pixel = [u8; 4];

/// One side: `direction` says where a place on it is.
#[inline(always)]
fn normalization_side(rows: &mut [[Pixel; NORMSIZE]; NORMSIZE], direction: impl Fn(f32, f32) -> [f32; 3]) {
    // from the middle of a side, -1 to 1
    let place = |i: usize| (i as f32 + 0.5) * (2.0 / NORMSIZE as f32) - 1.0;
    for (y, row) in rows.iter_mut().enumerate() {
        let t = place(y);
        for (x, pixel) in row.iter_mut().enumerate() {
            let v = direction(place(x), t);
            let intensity = (127.0 / ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) as f64).sqrt()) as f32;
            // always 1 to 255
            let color = |v: f32| c_int_f32(128.0 + intensity * v) as u8;
            *pixel = [color(v[2]), color(v[1]), color(v[0]), 255];
        }
    }
}

/// `R_BuildNormalizationCube`: each pixel is the direction it is in, as a color
fn normalization_cube(pixels: &mut [[[Pixel; NORMSIZE]; NORMSIZE]; 6]) {
    let [right, left, front, back, up, down] = pixels;
    normalization_side(right, |s, t| [1.0, -t, -s]);
    normalization_side(left, |s, t| [-1.0, -t, s]);
    normalization_side(front, |s, t| [s, 1.0, t]);
    normalization_side(back, |s, t| [s, -1.0, -t]);
    normalization_side(up, |s, t| [s, -t, 1.0]);
    normalization_side(down, |s, t| [-s, -t, -1.0]);
}

/// The first loop of `R_BuildFogTexture`: how much is left of a color after a part of the range of the fog.
/// `trace` gets the distance and what the fog leaves, before and after its alpha.
fn fog_mask(table: &mut [f32; FOGMASKTABLEWIDTH], [start, alpha, range, density]: [f32; 4], exp2: bool, trace: impl Fn(f64, f64, f64)) {
    let step = (range / FOGMASKTABLEWIDTH as f32) as f64;
    for (x, out) in table.iter_mut().enumerate() {
        let distance = x as f64 * step - start as f64;
        // C's max
        let d = if 0.0 > distance { 0.0 } else { distance };
        let left = if exp2 { ((-density * density) as f64 * 0.0001 * d * d).exp() } else { (-density as f64 * 0.004 * d).exp() };
        let visible = 1.0 - (1.0 - left) * alpha as f64;
        trace(distance, left, visible);
        *out = super::env::bound(0.0, visible, 1.0) as f32;
    }
}

/// The second loop: the pixels of the texture
fn fog_pixels(table: &[f32; FOGMASKTABLEWIDTH]) -> [Pixel; FOGWIDTH] {
    core::array::from_fn(|x| {
        let b = (table[x * (FOGMASKTABLEWIDTH - 1) / (FOGWIDTH - 1)] * 255.0) as u8;
        [b, b, b, 255]
    })
}

/// The loops of `R_BuildFogHeightTexture`: the average color of the layers of fog from each height to each other.
///
/// The C adds them up for each pair. The sums are whole numbers below 2^24, so the difference of two sums from the start
/// is the same float.
fn fog_height(layers: &[Pixel], table: &mut [Pixel]) {
    let size = layers.len();
    let mut sums = Vec::with_capacity(size + 1);
    let mut sum = [0u32; 4];
    sums.push(sum);
    for l in layers {
        for (s, &l) in sum.iter_mut().zip(l) {
            *s += l as u32;
        }
        sums.push(sum);
    }
    for (y, row) in table.chunks_exact_mut(size).enumerate() {
        for (x, out) in row.iter_mut().enumerate() {
            let (a, b) = (&sums[x.min(y)], &sums[x.max(y) + 1]);
            let f = 1.0 / (x.abs_diff(y) + 1) as f32;
            *out = core::array::from_fn(|i| ((b[i] - a[i]) as f32 * f) as u8);
        }
    }
}

/// # Safety
/// `pixels` has room for 6 * 64 * 64.
#[no_mangle]
pub unsafe extern "C" fn xrs_table_normalcube(pixels: *mut Pixel) {
    normalization_cube(&mut *(pixels as *mut _));
}

/// Makes `r_refdef.fogmasktable` and the pixels for its texture. `params`: start, alpha, range and density of the fog.
///
/// # Safety
/// `table` has 1024 floats, `params` 4, and `pixels` has room for 256.
#[no_mangle]
pub unsafe extern "C" fn xrs_table_fog(table: *mut f32, params: *const [f32; 4], exp2: bool, trace: Option<unsafe extern "C" fn(f64, f64, f64)>, pixels: *mut [Pixel; FOGWIDTH]) {
    let table = &mut *(table as *mut [f32; FOGMASKTABLEWIDTH]);
    fog_mask(table, *params, exp2, |d, left, visible| {
        if let Some(trace) = trace {
            trace(d, left, visible)
        }
    });
    *pixels = fog_pixels(table);
}

/// # Safety
/// `layers` has `size` pixels, `table` `size` * `size`.
#[no_mangle]
pub unsafe extern "C" fn xrs_table_fogheight(layers: *const Pixel, size: c_int, table: *mut Pixel) {
    if size > 0 {
        let size = size as usize;
        fog_height(core::slice::from_raw_parts(layers, size), core::slice::from_raw_parts_mut(table, size * size));
    }
}
