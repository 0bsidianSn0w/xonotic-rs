// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/image.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Whole-image pixel routines: swizzling and flipping (Image_CopyMux), palettes, gamma and sRGB tables, colors
//! under transparent pixels (fixtransparentpixels), and normal maps from height maps.

use core::ffi::c_int;
use std::sync::OnceLock;

/// Image_CopyAlphaFromBlueBGRA: the alpha of each output pixel becomes the blue of the input pixel.
///
/// # Safety
/// Both valid for w * h pixels of 4 bytes, not overlapping.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_copyalphafromblue(outpixels: *mut u8, inpixels: *const u8, w: c_int, h: c_int) {
    let n = w.max(0) as usize * h.max(0) as usize;
    let out = core::slice::from_raw_parts_mut(outpixels as *mut [u8; 4], n);
    let inp = core::slice::from_raw_parts(inpixels as *const [u8; 4], n);
    for (o, i) in out.iter_mut().zip(inp) {
        *o = (u32::from_le_bytes(*o) & 0x00ff_ffff | (i[0] as u32) << 24).to_le_bytes();
    }
}

/// How Image_CopyMux walks the input: by rows, or (diagonal) by columns; each direction may be reversed.
#[derive(Clone, Copy)]
struct Walk {
    w: usize,
    h: usize,
    flipx: bool,
    flipy: bool,
    diagonal: bool,
}

impl Walk {
    /// The input pixel number where the input row for (output) row y starts.
    #[inline(always)]
    fn row(self, y: usize) -> usize {
        (if self.flipy { self.h - 1 - y } else { y }) * self.w
    }

    /// Calls `px(output pixel, input pixel number)` for every pixel of `nout` bytes.
    #[inline(always)]
    fn run(self, out: &mut [u8], nout: usize, px: impl Fn(&mut [u8], usize)) {
        let Walk { w, h, flipx, diagonal, .. } = self;
        if !diagonal {
            for (y, line) in out.chunks_exact_mut(w * nout).enumerate() {
                let row = self.row(y);
                for (x, o) in line.chunks_exact_mut(nout).enumerate() {
                    px(o, row + if flipx { w - 1 - x } else { x });
                }
            }
            return;
        }
        // output row x is input column x: a few columns at a time, to use the whole of each input cache line
        const BLOCK: usize = 8;
        for (b, lines) in out.chunks_mut(h * nout * BLOCK).enumerate() {
            for y in 0..h {
                let row = self.row(y);
                for (x, line) in lines.chunks_exact_mut(h * nout).enumerate() {
                    let x = b * BLOCK + x;
                    px(&mut line[y * nout..][..nout], row + if flipx { w - 1 - x } else { x });
                }
            }
        }
    }
}

/// CopyMux from 4-component pixels to O = 3 or 4, with each index a component or a constant.
fn mux4<const O: usize>(out: &mut [u8], inp: &[[u8; 4]], walk: Walk, indices: &[c_int]) {
    let index: [usize; O] = core::array::from_fn(|c| (indices[c] & 3) as usize);
    let keep: [u8; O] = core::array::from_fn(|c| if indices[c] < 0 { 0 } else { 255 });
    let constant: [u8; O] = core::array::from_fn(|c| if indices[c] < 0 { indices[c] as u8 } else { 0 });
    let px = |o: &mut [u8], i: usize| {
        let p = &inp[i];
        let v: [u8; O] = core::array::from_fn(|c| p[index[c] & 3] & keep[c] | constant[c]);
        o.copy_from_slice(&v);
    };
    if walk.diagonal {
        return walk.run(out, O, px);
    }
    let w = walk.w;
    for (y, line) in out.chunks_exact_mut(w * O).enumerate() {
        let row = &inp[walk.row(y)..][..w];
        #[allow(unused_mut)]
        let mut x = 0;
        #[cfg(target_arch = "x86_64")]
        // SAFETY: SSE2 is part of x86_64; reads 4 pixels of `row` and writes 4 of `line`, both with x + 4 <= w
        unsafe {
            use core::arch::x86_64::*;
            let m = _mm_set1_epi32(255);
            let from = index.map(|i| _mm_cvtsi32_si128(i as i32 * 8));
            let to: [__m128i; O] = core::array::from_fn(|c| _mm_cvtsi32_si128(c as i32 * 8));
            let keep = keep.map(|k| _mm_set1_epi32(k as i32));
            let mut fixed = _mm_setzero_si128();
            for c in 0..O {
                fixed = _mm_or_si128(fixed, _mm_sll_epi32(_mm_and_si128(_mm_set1_epi32(constant[c] as i32), m), to[c]));
            }
            while x + 4 <= w {
                let first = if walk.flipx { w - 4 - x } else { x };
                let mut v = _mm_loadu_si128(row.as_ptr().add(first) as *const __m128i);
                if walk.flipx {
                    v = _mm_shuffle_epi32(v, 0b00_01_10_11);
                }
                let mut r = fixed;
                for c in 0..O {
                    r = _mm_or_si128(r, _mm_sll_epi32(_mm_and_si128(_mm_srl_epi32(v, from[c]), keep[c]), to[c]));
                }
                let o = line.as_mut_ptr().add(x * O);
                if O == 4 {
                    _mm_storeu_si128(o as *mut __m128i, r);
                } else {
                    // close the gaps: 3 + 3 bytes in each half, then the halves (8 + 4 bytes)
                    let even = _mm_and_si128(r, _mm_set1_epi64x(0x00ff_ffff));
                    let half = _mm_or_si128(even, _mm_slli_epi64(_mm_srli_epi64(r, 32), 24));
                    let high = _mm_unpackhi_epi64(half, half);
                    _mm_storel_epi64(o as *mut __m128i, _mm_or_si128(half, _mm_slli_epi64(high, 48)));
                    (o.add(8) as *mut i32).write_unaligned(_mm_cvtsi128_si32(_mm_srli_epi64(high, 16)));
                }
                x += 4;
            }
        }
        for x in x..w {
            px(&mut line[x * O..][..O], walk.row(y) + if walk.flipx { w - 1 - x } else { x });
        }
    }
}

fn copymux(out: &mut [u8], inp: &[u8], walk: Walk, nin: usize, indices: &[c_int]) {
    let nout = indices.len();
    if nin == 4 && indices.iter().all(|&i| i < 4) {
        let (px, _) = inp.as_chunks::<4>();
        if indices == [0, 1, 2, 3] && !walk.flipx && !walk.diagonal {
            for (y, o) in out.chunks_exact_mut(walk.w * 4).enumerate() {
                o.copy_from_slice(&inp[walk.row(y) * 4..][..walk.w * 4]);
            }
            return;
        }
        match nout {
            4 => return mux4::<4>(out, px, walk, indices),
            3 => return mux4::<3>(out, px, walk, indices),
            _ => {}
        }
    }
    walk.run(out, nout, |o, i| {
        for (o, &index) in o.iter_mut().zip(indices) {
            // an index past the pixel reads the next one, as in the C, but 0 after the end of the image
            *o = if index < 0 { index as u8 } else { inp.get(i * nin + index as usize).copied().unwrap_or(0) };
        }
    });
}

/// Image_CopyMux: swizzles components and flips. An index with the top bit set is stored (its low byte) instead.
///
/// # Safety
/// `inpixels` valid for inputwidth * inputheight * numinputcomponents bytes, `outpixels` for the same number of
/// pixels of numoutputcomponents, not overlapping; numoutputcomponents indices.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_image_copymux(outpixels: *mut u8, inpixels: *const u8, inputwidth: c_int, inputheight: c_int, inputflipx: bool, inputflipy: bool, inputflipdiagonal: bool, numoutputcomponents: c_int, numinputcomponents: c_int, outputinputcomponentindices: *const c_int) {
    if inputwidth <= 0 || inputheight <= 0 || numoutputcomponents <= 0 || numinputcomponents <= 0 {
        return;
    }
    let (w, h) = (inputwidth as usize, inputheight as usize);
    let (nout, nin) = (numoutputcomponents as usize, numinputcomponents as usize);
    copymux(
        core::slice::from_raw_parts_mut(outpixels, w * h * nout),
        core::slice::from_raw_parts(inpixels, w * h * nin),
        Walk { w, h, flipx: inputflipx, flipy: inputflipy, diagonal: inputflipdiagonal },
        nin,
        core::slice::from_raw_parts(outputinputcomponentindices, nout),
    );
}

/// Image_GammaRemapRGB
///
/// # Safety
/// `inp` and `out` valid for `pixels` * 3 bytes (they may be the same), the tables for 256 bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_gammaremaprgb(inp: *const u8, out: *mut u8, pixels: c_int, gammar: *const u8, gammag: *const u8, gammab: *const u8) {
    for i in 0..pixels.max(0) as usize {
        let (i, o) = (inp.add(i * 3), out.add(i * 3));
        *o = *gammar.add(*i as usize);
        *o.add(1) = *gammag.add(*i.add(1) as usize);
        *o.add(2) = *gammab.add(*i.add(2) as usize);
    }
}

/// Palette indices to colors. Eight indices per load and two colors per store: the stores are what limits this.
#[inline]
pub(super) fn copy8bit(inp: &[u8], out: &mut [u32], palette: &[u32; 256]) {
    let (inp8, inp1) = inp[..out.len()].as_chunks::<8>();
    let (out8, out1) = out.as_chunks_mut::<8>();
    for (o, i) in out8.iter_mut().zip(inp8) {
        let i = u64::from_le_bytes(*i);
        let color = |n: u32| palette[(i >> (n * 8)) as usize & 255];
        let pair = |n: u32| {
            let (a, b) = (color(n) as u64, color(n + 1) as u64);
            if cfg!(target_endian = "little") { a | b << 32 } else { a << 32 | b }
        };
        let words = [pair(0), pair(2), pair(4), pair(6)];
        // SAFETY: both are 32 bytes, and write_unaligned needs no alignment
        unsafe { (o as *mut [u32; 8] as *mut [u64; 4]).write_unaligned(words) }
    }
    for (o, &i) in out1.iter_mut().zip(inp1) {
        *o = palette[i as usize];
    }
}

/// Image_Copy8bitBGRA
///
/// # Safety
/// `inp` valid for `pixels` bytes, `out` for as many pixels of 4 bytes (4-byte aligned, as the C needs too), not
/// overlapping; `pal` 256 colors.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_copy8bit(inp: *const u8, out: *mut u8, pixels: c_int, pal: *const u32) {
    if pixels <= 0 {
        return;
    }
    let n = pixels as usize;
    copy8bit(core::slice::from_raw_parts(inp, n), core::slice::from_raw_parts_mut(out as *mut u32, n), &*(pal as *const [u32; 256]));
}

// The two sRGB tables. pow is the C library's, called with the promoted floats the C passes; the math is from
// http://www.opengl.org/registry/specs/EXT/texture_sRGB.txt

/// floor(Image_LinearFloatFromsRGB(i) * 255 + 0.5)
fn linear_from_srgb() -> &'static [u8; 256] {
    static TABLE: OnceLock<[u8; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        core::array::from_fn(|i| {
            let c = i as f32 * (1.0f32 / 255.0);
            let l = if c <= 0.04045f32 { c * (1.0f32 / 12.92) } else { (((c + 0.055f32) * (1.0f32 / 1.055)) as f64).powf(2.4f32 as f64) as f32 };
            (l * 255.0 + 0.5).floor() as i32 as u8
        })
    })
}

/// floor(bound(0, Image_sRGBFloatFromLinear_Lightmap(i), 1) * 255 + 0.5): lightmaps hold half the light
fn srgb_from_linear_lightmap() -> &'static [u8; 256] {
    static TABLE: OnceLock<[u8; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        core::array::from_fn(|i| {
            let c = i as f32 * (2.0f32 / 255.0);
            let s = if c < 0.0031308f32 { c * 12.92f32 } else { 1.055f32 * (c as f64).powf((1.0f32 / 2.4f32) as f64) as f32 - 0.055f32 } * 0.5;
            (s.clamp(0.0, 1.0) * 255.0 + 0.5).floor() as i32 as u8
        })
    })
}

/// b, g and r through a table; `pout` and `pin` may be the same (they are in the engine)
unsafe fn remap_colors(pout: *mut u8, pin: *const u8, numpixels: c_int, table: &[u8; 256]) {
    let n = numpixels.max(0) as usize;
    let map = |v: u64, shift: u32| (table[(v >> shift) as usize & 255] as u64) << shift;
    let pixel = |v: u64, shift: u32| map(v, shift) | map(v, shift + 8) | map(v, shift + 16);
    // two pixels per load and store
    for i in 0..n / 2 {
        let v = u64::from_le((pin as *const u64).add(i).read_unaligned());
        let r = pixel(v, 0) | pixel(v, 32) | v & 0xff00_0000_ff00_0000;
        (pout as *mut u64).add(i).write_unaligned(r.to_le());
    }
    if n % 2 != 0 {
        let v = u32::from_le((pin as *const u32).add(n - 1).read_unaligned()) as u64;
        (pout as *mut u32).add(n - 1).write_unaligned(((pixel(v, 0) | v & 0xff00_0000) as u32).to_le());
    }
}

/// Image_MakeLinearColorsFromsRGB
///
/// # Safety
/// Both valid for `numpixels` pixels of 4 bytes; they may be the same.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_makelinearfromsrgb(pout: *mut u8, pin: *const u8, numpixels: c_int) {
    remap_colors(pout, pin, numpixels, linear_from_srgb());
}

/// Image_MakesRGBColorsFromLinear_Lightmap
///
/// # Safety
/// Both valid for `numpixels` pixels of 4 bytes; they may be the same.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_makesrgbfromlinear_lightmap(pout: *mut u8, pin: *const u8, numpixels: c_int) {
    remap_colors(pout, pin, numpixels, srgb_from_linear_lightmap());
}

/// fixtransparentpixels: gives every pixel of alpha 0 the average color of its neighbours (the image wraps), so
/// that filtering doesn't blend in whatever color hides there. Works inwards from the visible pixels, one layer
/// of pixels per round. Returns how many pixels changed.
///
/// The C scans the whole image twice per round. Here each round has the list of its pixels, and an image without
/// such pixels is done after counting. (The C also never frees its mask.)
fn fix_transparent(data: &mut [[u8; 4]], w: usize, h: usize) -> c_int {
    let transparent = data.iter().filter(|&&p| u32::from_le_bytes(p) >> 24 == 0).count();
    if transparent == 0 || transparent == data.len() {
        return 0; // nothing to do, or nothing to take a color from
    }
    // up, down, left, right
    let neighbours = |i: usize| {
        let (y, x) = (i / w, i % w);
        [
            if y == 0 { i + (h - 1) * w } else { i - w },
            if y == h - 1 { x } else { i + w },
            if x == 0 { i + w - 1 } else { i - 1 },
            if x == w - 1 { i + 1 - w } else { i + 1 },
        ]
    };
    const WAITING: u8 = 0;
    const QUEUED: u8 = 1; // in this round or the next: not a source yet
    const DONE: u8 = 2;
    let mut state: Vec<u8> = data.iter().map(|p| if p[3] == 0 { WAITING } else { DONE }).collect();
    let mut round: Vec<u32> = vec![];
    for i in 0..data.len() {
        if state[i] == WAITING && neighbours(i).iter().any(|&n| state[n] == DONE) {
            round.push(i as u32);
        }
    }
    for &i in &round {
        state[i as usize] = QUEUED;
    }
    let mut next: Vec<u32> = vec![];
    let mut changed = 0;
    while !round.is_empty() {
        for &i in &round {
            let i = i as usize;
            let (mut sum, mut weighted, mut alpha, mut count) = ([0u32; 3], [0u32; 3], 0u32, 0u32);
            for n in neighbours(i) {
                if state[n] == DONE {
                    let p = data[n].map(u32::from);
                    for c in 0..3 {
                        sum[c] += p[c];
                        weighted[c] += p[c] * p[3];
                    }
                    alpha += p[3];
                    count += 1;
                }
            }
            // weighted by alpha next to visible pixels, a plain average further in
            let (sum, total) = if alpha != 0 { (weighted, alpha) } else { (sum, count) };
            let color = sum.map(|s| ((s + total / 2) / total) as u8);
            changed += (data[i][..3] != color) as c_int;
            data[i][..3].copy_from_slice(&color);
        }
        for &i in &round {
            state[i as usize] = DONE;
        }
        for &i in &round {
            for n in neighbours(i as usize) {
                if state[n] == WAITING {
                    state[n] = QUEUED;
                    next.push(n as u32);
                }
            }
        }
        core::mem::swap(&mut round, &mut next);
        next.clear();
    }
    changed
}

/// fixtransparentpixels
///
/// # Safety
/// `data` valid for w * h pixels of 4 bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_fixtransparent(data: *mut u8, w: c_int, h: c_int) -> c_int {
    if w <= 0 || h <= 0 {
        return 0;
    }
    let (w, h) = (w as usize, h as usize);
    fix_transparent(core::slice::from_raw_parts_mut(data as *mut [u8; 4], w * h), w, h)
}

/// One pixel of the normal map: `dx`, `dy` are the slopes, `center` the pixel's own height (b + g + r).
fn normal_pixel(dx: i32, dy: i32, ibumpscale: f32, center: i32) -> [u8; 4] {
    let n = [dx as f32, dy as f32, ibumpscale];
    let mut ilength = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
    if ilength != 0.0 {
        ilength = (1.0f64 / (ilength as f64).sqrt()) as f32;
    }
    // |n| <= 1 or NaN (a zero bumpscale), which the C's conversion also makes 0 in the low byte
    let byte = |n: f32| (128.0f32 + n * ilength * 127.0f32) as i32 as u8;
    [byte(n[2]), byte(n[1]), byte(n[0]), (center / 3) as u8]
}

fn height(p: &[u8; 4]) -> i32 {
    p[0] as i32 + p[1] as i32 + p[2] as i32
}

/// Four pixels of normal_pixel at once, the first at x (0 < x, x + 4 < width).
///
/// # Safety
/// The rows are readable from x - 1 to x + 4 and `out` writable at x to x + 3.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
unsafe fn normal_pixels4(up: *const [u8; 4], mid: *const [u8; 4], down: *const [u8; 4], out: *mut [u8; 4], x: usize, ibumpscale: f32) {
    use core::arch::x86_64::*;
    let m = _mm_set1_epi32(255);
    let heights = |p: *const [u8; 4]| {
        let v = _mm_loadu_si128(p as *const __m128i);
        let bg = _mm_add_epi32(_mm_and_si128(v, m), _mm_and_si128(_mm_srli_epi32(v, 8), m));
        _mm_add_epi32(bg, _mm_and_si128(_mm_srli_epi32(v, 16), m))
    };
    let nx = _mm_cvtepi32_ps(_mm_sub_epi32(heights(mid.add(x - 1)), heights(mid.add(x + 1))));
    let ny = _mm_cvtepi32_ps(_mm_sub_epi32(heights(down.add(x)), heights(up.add(x))));
    let nz = _mm_set1_ps(ibumpscale);
    let len2 = _mm_add_ps(_mm_add_ps(_mm_mul_ps(nx, nx), _mm_mul_ps(ny, ny)), _mm_mul_ps(nz, nz));
    // the C takes the root and the reciprocal in double
    let inverse = |v: __m128| _mm_cvtpd_ps(_mm_div_pd(_mm_set1_pd(1.0), _mm_sqrt_pd(_mm_cvtps_pd(v))));
    let ilength = _mm_movelh_ps(inverse(len2), inverse(_mm_movehl_ps(len2, len2)));
    let ilength = _mm_and_ps(ilength, _mm_cmpneq_ps(len2, _mm_setzero_ps()));
    let byte = |n: __m128| {
        let v = _mm_add_ps(_mm_set1_ps(128.0), _mm_mul_ps(_mm_mul_ps(n, ilength), _mm_set1_ps(127.0)));
        _mm_and_si128(_mm_cvttps_epi32(v), m)
    };
    // center / 3, exact for these small numbers (at most 765)
    let a = _mm_mulhi_epu16(heights(mid.add(x)), _mm_set1_epi32(21846));
    let bg = _mm_or_si128(byte(nz), _mm_slli_epi32(byte(ny), 8));
    let ra = _mm_or_si128(_mm_slli_epi32(byte(nx), 16), _mm_slli_epi32(a, 24));
    _mm_storeu_si128(out.add(x) as *mut __m128i, _mm_or_si128(bg, ra));
}

fn heightmap_to_normalmap(inp: &[[u8; 4]], out: &mut [[u8; 4]], w: usize, h: usize, ibumpscale: f32) {
    for (y, o) in out.chunks_exact_mut(w).enumerate() {
        // the image wraps
        let row = |y: usize| &inp[y * w..][..w];
        let (up, mid, down) = (row(if y == 0 { h - 1 } else { y - 1 }), row(y), row(if y + 1 == h { 0 } else { y + 1 }));
        let pixel = |x: usize| {
            let (left, right) = (if x == 0 { w - 1 } else { x - 1 }, if x + 1 == w { 0 } else { x + 1 });
            normal_pixel(height(&mid[left]) - height(&mid[right]), height(&down[x]) - height(&up[x]), ibumpscale, height(&mid[x]))
        };
        o[0] = pixel(0);
        let mut x = 1;
        #[cfg(target_arch = "x86_64")]
        while x + 4 < w {
            // SAFETY: 0 < x and x + 4 < w, the length of all four rows
            unsafe { normal_pixels4(up.as_ptr(), mid.as_ptr(), down.as_ptr(), o.as_mut_ptr(), x, ibumpscale) };
            x += 4;
        }
        while x < w {
            o[x] = pixel(x);
            x += 1;
        }
    }
}

/// Image_HeightmapToNormalmap_BGRA
///
/// # Safety
/// Both valid for width * height pixels of 4 bytes, not overlapping.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_heightmaptonormalmap(inpixels: *const u8, outpixels: *mut u8, width: c_int, height: c_int, bumpscale: f32) {
    if width <= 0 || height <= 0 {
        return;
    }
    let (w, h) = (width as usize, height as usize);
    heightmap_to_normalmap(
        core::slice::from_raw_parts(inpixels as *const [u8; 4], w * h),
        core::slice::from_raw_parts_mut(outpixels as *mut [u8; 4], w * h),
        w,
        h,
        (255.0f32 * 6.0f32) / bumpscale,
    );
}
