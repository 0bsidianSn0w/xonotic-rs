// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c (R_Shadow_BounceGrid_BlurPixels_Task, R_Shadow_BounceGrid_ConvertPixelsAndUpload) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Blur of the grid and conversion to texture formats. The outermost pixels are never lit, blurred or converted.

use super::super::simd::V4;
use super::*;

/// the grid's dimensions, None if there is no inside
fn dims(s: &State) -> Option<[usize; 3]> {
    (s.resolution.iter().all(|&r| r >= 3) && s.pixelbands >= 1).then(|| s.resolution.map(|r| r as usize))
}

/// R_Shadow_BounceGrid_BlurPixels_Task: averages each pixel with its neighbours on x, then y, then z. The two pixel
/// buffers trade places.
///
/// # Safety
/// `state` valid, both `blurpixels` with `numpixels` pixels and not in use elsewhere.
#[no_mangle]
pub unsafe extern "C" fn xrs_bouncegrid_blur(state: *mut State) {
    let s = &mut *state;
    let i = (s.highpixels_index & 1) as usize;
    let (a, b) = (s.blurpixels[i], s.blurpixels[i ^ 1]);
    if let Some(dim) = dims(s) {
        let bands = s.pixelbands as usize;
        blur(a, b, dim, bands, 1);
        blur(b, a, dim, bands, dim[0]);
        blur(a, b, dim, bands, dim[0] * dim[1]);
    }
    s.highpixels_index ^= 1;
    s.highpixels = b;
}

/// R_Shadow_BounceGrid_BlurPixelsInDirection; `step`: pixels to the next one in that direction
unsafe fn blur(from: *const f32, to: *mut f32, dim: [usize; 3], bands: usize, step: usize) {
    for band in 0..bands {
        for z in 1..dim[2] - 1 {
            for y in 1..dim[1] - 1 {
                let row = ((band * dim[2] + z) * dim[1] + y) * dim[0];
                for i in row + 1..row + dim[0] - 1 {
                    let v = V4::load(from.add(4 * i)) + V4::load(from.add(4 * (i + step))) + V4::load(from.add(4 * (i - step)));
                    v.third().store(to.add(4 * i));
                }
            }
        }
    }
}

/// `VectorNormalize` of the first three lanes
#[inline(always)]
unsafe fn normalize3(p: *mut f32) {
    let v = p as *mut Vec3;
    *v = normalize(&*v);
}

/// The first part of R_Shadow_BounceGrid_ConvertPixelsAndUpload: makes the summed directions in the second band unit
/// length, as colors (0 to 1). As the C, this also sets the alpha of the third band.
///
/// # Safety
/// `state` valid, `highpixels` with `numpixels` pixels and not in use elsewhere.
#[no_mangle]
pub unsafe extern "C" fn xrs_bouncegrid_directions(state: *const State) {
    let s = &*state;
    let Some(dim) = dims(s) else { return };
    if s.pixelbands < 3 {
        return;
    }
    let (first, second) = (s.highpixels.add(4 * s.pixelsperband as usize), s.highpixels.add(8 * s.pixelsperband as usize));
    let half = V4::splat(0.5);
    for z in 0..dim[2] - 1 {
        for y in 0..dim[1] - 1 {
            let row = (z * dim[1] + y) * dim[0];
            for i in row + 1..row + dim[0] - 1 {
                let p = first.add(4 * i);
                let a = *p.add(3);
                if a != 0.0 {
                    normalize3(p);
                }
                (V4::load3(p) * half + half).store(p);
                *p.add(3) = a;
                *second.add(4 * i + 3) = 1.0;
            }
        }
    }
}

/// Converts all pixels that got light: `convert` for a lit pixel (with its band), `empty` per band for the others.
#[inline(always)]
unsafe fn convert<T: Copy>(s: &State, out: *mut [T; 4], empty: impl Fn(usize) -> [T; 4], before: impl Fn(*mut f32), convert: impl Fn(V4) -> [T; 4]) {
    let bands = s.pixelbands.max(0) as usize;
    let per = s.pixelsperband.max(0) as usize;
    let Some(dim) = dims(s) else {
        for band in 0..bands {
            core::slice::from_raw_parts_mut(out.add(band * per), per).fill(empty(band));
        }
        return;
    };
    let row = dim[0];
    if bands == 1 {
        core::slice::from_raw_parts_mut(out, per).fill(empty(0));
        for z in 1..dim[2] - 1 {
            for y in 1..dim[1] - 1 {
                let at = (z * dim[1] + y) * row;
                for i in at + 1..at + row - 1 {
                    let p = s.highpixels.add(4 * i);
                    let c = &*(p as *const Vec3);
                    if dot(c, c) != 0.0 {
                        *out.add(i) = convert(V4::load(p));
                    }
                }
            }
        }
        return;
    }
    let mut lit = Vec::with_capacity(row);
    for z in 0..dim[2] {
        for y in 0..dim[1] {
            let at = (z * dim[1] + y) * row;
            // which pixels of the row got light, by the first band
            lit.clear();
            if z > 0 && z < dim[2] - 1 && y > 0 && y < dim[1] - 1 {
                for x in 1..row - 1 {
                    let p = s.highpixels.add(4 * (at + x));
                    let c = &*(p as *const Vec3);
                    if dot(c, c) != 0.0 {
                        lit.push(x as u32);
                        before(p);
                    }
                }
            }
            for band in 0..bands {
                let at = band * per + at;
                let to = core::slice::from_raw_parts_mut(out.add(at), row);
                if lit.len() < row - 2 {
                    to.fill(empty(band));
                } else {
                    (to[0], to[row - 1]) = (empty(band), empty(band));
                }
                for &x in &lit {
                    to[x as usize] = convert(V4::load(s.highpixels.add(4 * (at + x as usize))));
                }
            }
        }
    }
}

/// The grid as BGRA bytes in `u8pixels`; normalizes the directions of lit pixels once more, as the C.
///
/// # Safety
/// `state` valid, `highpixels` and `u8pixels` with `numpixels` pixels and not in use elsewhere.
#[no_mangle]
pub unsafe extern "C" fn xrs_bouncegrid_tobgra8(state: *const State) {
    let s = &*state;
    let next = 4 * s.pixelsperband as usize;
    let directions = s.pixelbands > 1;
    let before = |p: *mut f32| {
        if directions {
            normalize3(p.add(next));
            *p.add(next + 3) = 1.0;
        }
    };
    // no direction is gray
    convert(s, s.u8pixels as *mut [u8; 4], |band| [if band == 1 { 128 } else { 0 }; 4], before, V4::bgra);
}

/// The grid as 16 bit floats in `fp16pixels`; negative values become 0.
///
/// # Safety
/// `state` valid, `highpixels` and `fp16pixels` with `numpixels` pixels and not in use elsewhere.
#[no_mangle]
pub unsafe extern "C" fn xrs_bouncegrid_tohalf(state: *const State) {
    let s = &*state;
    convert(s, s.fp16pixels as *mut [u16; 4], |_| [0; 4], |_| (), V4::half);
}
