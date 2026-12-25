// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_screen.c, engine/cap_avi.c and engine/cap_ogg.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The colors of screenshots and videos.

use crate::msg::write::c_int_f64;

/// `rgbtoyuvscaletable`: what red, green and blue add to Y, Cb and Cr
type Scale = [[[i16; 256]; 3]; 3];
/// `yuvnormalizetable`: into the range of a video signal
type Norm = [[u8; 256]; 3];

/// scr_screenshot_gammaboost, on a ramp from 0 to 65535
fn boosted(v: u16, gamma: f64) -> u16 {
    c_int_f64(0.5 + (v as f64 * (1.0 / 65535.0)).powf(gamma) * 65535.0) as u16
}

/// Brightens a BGRA screenshot in place (from SCR_ScreenShot; `ramp` from BuildGammaTable16).
///
/// # Safety
/// `pixels` has `count` of them, `ramp` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_shot_gamma(pixels: *mut [u8; 4], count: usize, ramp: *const [u16; 256], gammaboost: f32) {
    let gamma = 1.0 / gammaboost as f64;
    let table = (*ramp).map(|v| c_int_f64(boosted(v, gamma) as f64 * 255.0 / 65535.0 + 0.5) as u8);
    for [b, g, r, _] in core::slice::from_raw_parts_mut(pixels, count) {
        *b = table[*b as usize];
        *g = table[*g as usize];
        *r = table[*r as usize];
    }
}

/// The tables for a video (from SCR_CaptureVideo_BeginVideo); `ramps` from BuildGammaTable16.
///
/// # Safety
/// All valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_capture_tables(ramps: *mut [[u16; 256]; 3], gammaboost: f32, scale: *mut Scale, norm: *mut Norm) {
    /// of red, green and blue in Y, Cb and Cr
    const WEIGHTS: [[f64; 3]; 3] = [[0.299, 0.587, 0.114], [-0.169, -0.332, 0.5], [0.5, -0.419, -0.0813]];
    let (ramps, scale, norm) = (&mut *ramps, &mut *scale, &mut *norm);
    if gammaboost != 1.0 {
        let gamma = 1.0 / gammaboost as f64;
        for v in ramps.iter_mut().flatten() {
            *v = boosted(*v, gamma);
        }
    }
    for i in 0..256 {
        for (color, ramp) in ramps.iter().enumerate() {
            let v = (255 * ramp[i] as i32) as f64 / 65535.0;
            for (table, weights) in scale.iter_mut().zip(&WEIGHTS) {
                // rounded toward 0, so that the sums stay in range
                table[color][i] = c_int_f64(v * weights[color]) as i16;
            }
        }
        for (table, range) in norm.iter_mut().zip([236 - 16, 240 - 16, 240 - 16]) {
            table[i] = (16 + i * range / 256) as u8;
        }
    }
}

/// A k so that `i * k >> 16` is `table(i)` for every byte. The tables are straight lines unless there is a gamma, and
/// SSE2 multiplies 8 numbers that way at once.
#[cfg(any(target_arch = "x86_64", test))]
fn multiplier(table: impl Fn(usize) -> i32) -> Option<u16> {
    if table(0) != 0 {
        return None;
    }
    let (mut least, mut most) = (0u32, 0xffff);
    for i in 1..256 {
        let t = table(i);
        if !(0..256).contains(&t) {
            return None;
        }
        // t << 16 <= i * k < (t + 1) << 16
        least = least.max(((t as u32) << 16).div_ceil(i as u32));
        most = most.min((((t as u32 + 1) << 16) - 1) / i as u32);
    }
    (least <= most).then_some(least as u16)
}

/// The same for all tables. The second plane is table 1 (Cb), the third is table 2 (Cr).
#[cfg(target_arch = "x86_64")]
struct Fast {
    y: [u16; 3],
    y_range: u16,
    /// plane, color; and whether it is subtracted
    c: [[(u16, bool); 3]; 2],
    c_range: [u16; 2],
}

#[cfg(target_arch = "x86_64")]
impl Fast {
    fn new(scale: &Scale, norm: &Norm) -> Option<Self> {
        let mut f = Fast { y: [0; 3], y_range: multiplier(|i| norm[0][i] as i32 - 16)?, c: [[(0, false); 3]; 2], c_range: [0; 2] };
        for color in 0..3 {
            f.y[color] = multiplier(|i| scale[0][color][i] as i32)?;
            for plane in 0..2 {
                let table = &scale[plane + 1][color];
                let negative = table[255] < 0;
                f.c[plane][color] = (multiplier(|i| if negative { -(table[i] as i32) } else { table[i] as i32 })?, negative);
            }
        }
        for plane in 0..2 {
            f.c_range[plane] = multiplier(|i| norm[plane + 1][i] as i32 - 16)?;
        }
        Some(f)
    }

    /// Brightness of the first pixels of a row; returns how many it did.
    unsafe fn luma(&self, row: *const [u8; 4], out: *mut u8, w: usize) -> usize {
        use core::arch::x86_64::*;
        let k = self.y.map(|k| _mm_set1_epi16(k as i16));
        let (range, offset, byte) = (_mm_set1_epi16(self.y_range as i16), _mm_set1_epi16(16), _mm_set1_epi32(255));
        let eight = |p: *const [u8; 4]| {
            let (a, b) = (_mm_loadu_si128(p.cast()), _mm_loadu_si128(p.add(4).cast()));
            let blue = _mm_packs_epi32(_mm_and_si128(a, byte), _mm_and_si128(b, byte));
            let green = _mm_packs_epi32(_mm_and_si128(_mm_srli_epi32::<8>(a), byte), _mm_and_si128(_mm_srli_epi32::<8>(b), byte));
            let red = _mm_packs_epi32(_mm_and_si128(_mm_srli_epi32::<16>(a), byte), _mm_and_si128(_mm_srli_epi32::<16>(b), byte));
            let sum = _mm_add_epi16(_mm_add_epi16(_mm_mulhi_epu16(red, k[0]), _mm_mulhi_epu16(green, k[1])), _mm_mulhi_epu16(blue, k[2]));
            _mm_add_epi16(_mm_mulhi_epu16(sum, range), offset)
        };
        let done = w & !15;
        for x in (0..done).step_by(16) {
            _mm_storeu_si128(out.add(x).cast(), _mm_packus_epi16(eight(row.add(x)), eight(row.add(x + 8))));
        }
        done
    }

    /// Color of the first 2x2 blocks of two rows; returns how many blocks it did.
    unsafe fn chroma(&self, rows: [*const [u8; 4]; 2], out: [*mut u8; 2], blocks: usize) -> usize {
        use core::arch::x86_64::*;
        let (zero, middle, offset) = (_mm_setzero_si128(), _mm_set1_epi16(128), _mm_set1_epi16(16));
        let k = self.c.map(|p| p.map(|(k, negative)| (_mm_set1_epi16(k as i16), _mm_set1_epi16(-(negative as i16)))));
        let range = self.c_range.map(|k| _mm_set1_epi16(k as i16));
        // two blocks as 16 bit sums: b g r a, b g r a
        let two = |x: usize| {
            let (a, b) = (_mm_loadu_si128(rows[0].add(x).cast()), _mm_loadu_si128(rows[1].add(x).cast()));
            let low = _mm_add_epi16(_mm_unpacklo_epi8(a, zero), _mm_unpacklo_epi8(b, zero));
            let high = _mm_add_epi16(_mm_unpackhi_epi8(a, zero), _mm_unpackhi_epi8(b, zero));
            _mm_srli_epi16::<2>(_mm_add_epi16(_mm_unpacklo_epi64(low, high), _mm_unpackhi_epi64(low, high)))
        };
        let done = blocks & !7;
        for i in (0..done).step_by(8) {
            let [p, q, r, s] = [two(i * 2), two(i * 2 + 4), two(i * 2 + 8), two(i * 2 + 12)];
            // b b b b g g g g, r r r r a a a a
            let sorted = |p, q| {
                let (low, high) = (_mm_unpacklo_epi16(p, q), _mm_unpackhi_epi16(p, q));
                (_mm_unpacklo_epi16(low, high), _mm_unpackhi_epi16(low, high))
            };
            let ((bg0, ra0), (bg1, ra1)) = (sorted(p, q), sorted(r, s));
            let colors = [_mm_unpacklo_epi64(ra0, ra1), _mm_unpackhi_epi64(bg0, bg1), _mm_unpacklo_epi64(bg0, bg1)];
            for plane in 0..2 {
                let mut sum = middle;
                for (color, (k, sign)) in colors.iter().zip(k[plane]) {
                    let v = _mm_mulhi_epu16(*color, k);
                    sum = _mm_add_epi16(sum, _mm_sub_epi16(_mm_xor_si128(v, sign), sign));
                }
                let v = _mm_add_epi16(_mm_mulhi_epu16(sum, range[plane]), offset);
                _mm_storel_epi64(out[plane].add(i).cast(), _mm_packus_epi16(v, v));
            }
        }
        done
    }
}

/// A frame from OpenGL (BGRA, upside down) as planes of Y, Cb and Cr, the last two with half the width and height; of
/// odd sizes they leave out the last column and row.
///
/// # Safety
/// `pixels` has `width * height`; the planes have rows for all of them, `ystride` and `cstride` bytes apart. The
/// tables are from `xrs_capture_tables`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_capture_yuv(pixels: *const [u8; 4], width: i32, height: i32, scale: *const Scale, norm: *const Norm, yplane: *mut u8, ystride: isize, cbplane: *mut u8, crplane: *mut u8, cstride: isize) {
    if width <= 0 || height <= 0 {
        return;
    }
    let (w, h, scale, norm) = (width as usize, height as usize, &*scale, &*norm);
    #[cfg(target_arch = "x86_64")]
    let fast = Fast::new(scale, norm);
    // (sums of weights are in range; the mask is for the compiler)
    let color = |plane: usize, [b, g, r]: [usize; 3], middle: i32| {
        let sum = scale[plane][0][r & 255] as i32 + scale[plane][1][g & 255] as i32 + scale[plane][2][b & 255] as i32 + middle;
        norm[plane][sum as usize & 255]
    };
    for y in 0..h {
        let row = pixels.add((h - 1 - y) * w);
        let out = yplane.offset(y as isize * ystride);
        let mut x = 0;
        #[cfg(target_arch = "x86_64")]
        if let Some(fast) = &fast {
            x = fast.luma(row, out, w);
        }
        while x < w {
            let [b, g, r, _] = (*row.add(x)).map(usize::from);
            *out.add(x) = color(0, [b, g, r], 0);
            x += 1;
        }
        if y % 2 == 1 || y / 2 >= h / 2 {
            continue;
        }
        let above = row.sub(w);
        let out = [cbplane, crplane].map(|p| p.offset((y / 2) as isize * cstride));
        let mut x = 0;
        #[cfg(target_arch = "x86_64")]
        if let Some(fast) = &fast {
            x = fast.chroma([above, row], out, w / 2);
        }
        while x < w / 2 {
            let four = [above.add(x * 2), above.add(x * 2 + 1), row.add(x * 2), row.add(x * 2 + 1)].map(|p| *p);
            let mean = core::array::from_fn(|c| four.iter().map(|p| p[c] as usize).sum::<usize>() >> 2);
            for (plane, out) in out.iter().enumerate() {
                *out.add(x) = color(plane + 1, mean, 128);
            }
            x += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// without a gamma every table is a multiplication, so that the fast way is taken
    #[test]
    fn tables_are_lines() {
        let mut ramps = [core::array::from_fn(|i| i as u16 * 257); 3];
        let (mut scale, mut norm) = ([[[0; 256]; 3]; 3], [[0; 256]; 3]);
        // Safety: all valid
        unsafe { xrs_capture_tables(&mut ramps, 1.0, &mut scale, &mut norm) };
        for t in scale.iter().flatten() {
            let k = multiplier(|i| (t[i] as i32).abs()).unwrap();
            assert!((0..256).all(|i| (i * k as i32) >> 16 == (t[i as usize] as i32).abs()));
        }
        for t in &norm {
            assert!(multiplier(|i| t[i] as i32 - 16).is_some());
        }
    }
}
