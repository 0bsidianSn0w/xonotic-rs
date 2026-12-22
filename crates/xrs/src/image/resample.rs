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

//! Scaling: Image_Resample32 (to any size, nearest or bilinear) and Image_MipReduce32 (halving, for mipmaps).

use super::print;
use core::ffi::c_int;

/// (hi - lo) * lerp >> 16, plus lo, for each byte of two rows; `lerp` < 65536
fn lerp_rows(lo: &[u8], hi: &[u8], out: &mut [u8], lerp: u32) {
    let n = out.len();
    let (lo, hi) = (&lo[..n], &hi[..n]);
    #[allow(unused_mut)]
    let mut i = 0;
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE2 is part of x86_64; 16 bytes at i are inside all three slices
    unsafe {
        use core::arch::x86_64::*;
        let zero = _mm_setzero_si128();
        let l = _mm_set1_epi16(lerp as i16);
        while i + 16 <= n {
            let a = _mm_loadu_si128(lo.as_ptr().add(i) as *const __m128i);
            let b = _mm_loadu_si128(hi.as_ptr().add(i) as *const __m128i);
            let x = lerp16(_mm_unpacklo_epi8(a, zero), _mm_unpacklo_epi8(b, zero), l);
            let y = lerp16(_mm_unpackhi_epi8(a, zero), _mm_unpackhi_epi8(b, zero), l);
            _mm_storeu_si128(out.as_mut_ptr().add(i) as *mut __m128i, _mm_packus_epi16(x, y));
            i += 16;
        }
    }
    for i in i..n {
        out[i] = lerp_byte(lo[i], hi[i], lerp);
    }
}

#[inline(always)]
fn lerp_byte(a: u8, b: u8, lerp: u32) -> u8 {
    (((b as i32 - a as i32) * lerp as i32) >> 16).wrapping_add(a as i32) as u8
}

/// lerp_byte on 16-bit lanes. The multiply is unsigned: a negative difference d counts as d + 65536, which adds
/// exactly `l` to the high half, taken off again.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
unsafe fn lerp16(a: core::arch::x86_64::__m128i, b: core::arch::x86_64::__m128i, l: core::arch::x86_64::__m128i) -> core::arch::x86_64::__m128i {
    use core::arch::x86_64::*;
    let d = _mm_sub_epi16(b, a);
    let high = _mm_sub_epi16(_mm_mulhi_epu16(d, l), _mm_and_si128(_mm_srai_epi16(d, 15), l));
    _mm_add_epi16(a, high)
}

/// The 16.16 step of the C, computed in float. (A quotient too big for an int is only possible with a single
/// output pixel, which never uses the step.)
fn step(insize: usize, outsize: usize) -> u64 {
    (insize as f32 * 65536.0 / outsize as f32) as i32 as u64
}

/// Image_Resample32LerpLine: one row to `out.len() / 4` pixels
fn lerp_line(inp: &[u8], out: &mut [u8]) {
    let (inwidth, outwidth) = (inp.len() / 4, out.len() / 4);
    let fstep = step(inwidth, outwidth);
    let endx = inwidth - 1;
    // the pixels before the last input pixel have a right neighbour to blend with
    let blended = if fstep == 0 { outwidth } else { ((endx as u64) << 16).div_ceil(fstep).min(outwidth as u64) as usize };
    let blended = if endx == 0 { 0 } else { blended };
    let pair = |j: usize| -> (&[u8; 8], u32) {
        let f = j as u64 * fstep;
        let x = (f >> 16) as usize * 4;
        (inp[x..x + 8].try_into().unwrap(), f as u32 & 0xffff)
    };
    let (body, tail) = out.split_at_mut(blended * 4);
    #[allow(unused_mut)]
    let mut j = 0;
    #[cfg(target_arch = "x86_64")]
    for o in body.chunks_exact_mut(8) {
        let ((p, lp), (q, lq)) = (pair(j), pair(j + 1));
        // SAFETY: SSE2 is part of x86_64; the loads and the store are 8 bytes, the size of p, q and o
        unsafe {
            use core::arch::x86_64::*;
            let zero = _mm_setzero_si128();
            let p = _mm_unpacklo_epi8(_mm_loadl_epi64(p.as_ptr() as *const __m128i), zero);
            let q = _mm_unpacklo_epi8(_mm_loadl_epi64(q.as_ptr() as *const __m128i), zero);
            let l = _mm_cvtsi32_si128((lp | lq << 16) as i32);
            let l = _mm_unpacklo_epi16(l, l);
            let l = _mm_unpacklo_epi32(l, l);
            let r = lerp16(_mm_unpacklo_epi64(p, q), _mm_unpackhi_epi64(p, q), l);
            _mm_storel_epi64(o.as_mut_ptr() as *mut __m128i, _mm_packus_epi16(r, r));
        }
        j += 2;
    }
    for (j, o) in body.chunks_exact_mut(4).enumerate().skip(j) {
        let (p, l) = pair(j);
        for c in 0..4 {
            o[c] = lerp_byte(p[c], p[c + 4], l);
        }
    }
    for o in tail.chunks_exact_mut(4) {
        o.copy_from_slice(&inp[endx * 4..]);
    }
}

/// Image_Resample32Lerp. The C computes positions in an int, so images 32768 or more pixels wide or high make it
/// read before the image; the positions here don't overflow. It also reads (and ignores) a second row of
/// one-row images.
///
/// Quirk kept from the C: the rows level with or below the last input row (which have nothing to blend with) are all
/// written to the place of the first of them, so the output rows after that one keep what the buffer held before.
fn lerp_image(inp: &[u8], inwidth: usize, inheight: usize, out: &mut [u8], outwidth: usize, outheight: usize) {
    let fstep = step(inheight, outheight);
    let endy = inheight - 1;
    let inrow = |y: usize| &inp[y * inwidth * 4..][..inwidth * 4];
    let mut rows = vec![0u8; outwidth * 4 * 2];
    // the scaled input rows y and y + 1, each made when first needed
    let (mut row1, mut row2) = rows.split_at_mut(outwidth * 4);
    let (mut have1, mut have2) = (usize::MAX, usize::MAX);
    for (i, o) in out.chunks_exact_mut(outwidth * 4).enumerate() {
        let f = i as u64 * fstep;
        let (y, lerp) = (((f >> 16) as usize).min(endy), f as u32 & 0xffff);
        if have1 != y {
            if have2 == y {
                core::mem::swap(&mut row1, &mut row2);
                have2 = have1;
            } else {
                lerp_line(inrow(y), row1);
            }
            have1 = y;
        }
        if y == endy {
            o.copy_from_slice(row1);
            return; // see above
        }
        if lerp != 0 {
            if have2 != y + 1 {
                lerp_line(inrow(y + 1), row2);
                have2 = y + 1;
            }
            lerp_rows(row1, row2, o, lerp);
        } else {
            o.copy_from_slice(row1);
        }
    }
}

/// Image_Resample32Nolerp (also without the overflow of images 32768 or more wide)
fn nearest_image(inp: &[u8], inwidth: usize, inheight: usize, out: &mut [u8], outwidth: usize, outheight: usize) {
    let fracstep = ((inwidth as u64) << 16) / outwidth as u64;
    let mut last = usize::MAX;
    for i in 0..outheight {
        let y = (i as u64 * inheight as u64 / outheight as u64) as usize;
        let (done, rest) = out.split_at_mut(i * outwidth * 4);
        let o = &mut rest[..outwidth * 4];
        if y == last {
            o.copy_from_slice(&done[(i - 1) * outwidth * 4..]);
            continue;
        }
        last = y;
        let row = &inp[y * inwidth * 4..][..inwidth * 4].as_chunks::<4>().0[..inwidth];
        let mut frac = fracstep >> 1;
        for o in o.as_chunks_mut::<4>().0 {
            // SAFETY: frac is at most fracstep / 2 + (outwidth - 1) * fracstep < outwidth * fracstep <=
            // inwidth * 65536
            *o = unsafe { *row.get_unchecked((frac >> 16) as usize) };
            frac += fracstep;
        }
    }
}

/// Image_Resample32
///
/// # Safety
/// `indata` valid for inwidth * inheight pixels of 4 bytes, `outdata` for outwidth * outheight, not overlapping.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_image_resample32(indata: *const u8, inwidth: c_int, inheight: c_int, indepth: c_int, outdata: *mut u8, outwidth: c_int, outheight: c_int, outdepth: c_int, quality: c_int) {
    if indepth != 1 || outdepth != 1 {
        return print("Image_Resample: 3D resampling not supported\n");
    }
    if inwidth <= 0 || inheight <= 0 || outwidth <= 0 || outheight <= 0 {
        return;
    }
    let (iw, ih, ow, oh) = (inwidth as usize, inheight as usize, outwidth as usize, outheight as usize);
    let inp = core::slice::from_raw_parts(indata, iw * ih * 4);
    let out = core::slice::from_raw_parts_mut(outdata, ow * oh * 4);
    if quality != 0 {
        lerp_image(inp, iw, ih, out, ow, oh);
    } else {
        nearest_image(inp, iw, ih, out, ow, oh);
    }
}

/// One output row of the box filter: each pixel is the average (rounded down) of the pixel at 2x (or x, if not
/// `halfwidth`), its right neighbour (if `halfwidth`), and the same in the row `next` bytes on (if `halfheight`).
///
/// # Safety
/// The input pixels named above are readable and `width` output pixels writable. `out` may be the input buffer if
/// it is not after `inp`: every step reads all of its input before it writes.
#[inline(always)]
unsafe fn box_row<const HALFWIDTH: bool, const HALFHEIGHT: bool>(inp: *const u8, next: usize, out: *mut u8, width: usize) {
    let instep = if HALFWIDTH { 8 } else { 4 };
    #[allow(unused_mut)]
    let mut x = 0;
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::*;
        let zero = _mm_setzero_si128();
        // sums (at most 4 * 255) of the pixels of 16 input bytes over the rows, then of neighbours: 2 pixels
        let half = |a: __m128i, b: __m128i| {
            let mut lo = _mm_unpacklo_epi8(a, zero);
            let mut hi = _mm_unpackhi_epi8(a, zero);
            if HALFHEIGHT {
                lo = _mm_add_epi16(lo, _mm_unpacklo_epi8(b, zero));
                hi = _mm_add_epi16(hi, _mm_unpackhi_epi8(b, zero));
            }
            _mm_add_epi16(_mm_unpacklo_epi64(lo, hi), _mm_unpackhi_epi64(lo, hi))
        };
        while x + 4 <= width {
            let load = |i: usize| _mm_loadu_si128(inp.add(x * instep + i) as *const __m128i);
            let r = if HALFWIDTH {
                let (b0, b1) = if HALFHEIGHT { (load(next), load(next + 16)) } else { (zero, zero) };
                let (s0, s1) = (half(load(0), b0), half(load(16), b1));
                if HALFHEIGHT {
                    _mm_packus_epi16(_mm_srli_epi16(s0, 2), _mm_srli_epi16(s1, 2))
                } else {
                    _mm_packus_epi16(_mm_srli_epi16(s0, 1), _mm_srli_epi16(s1, 1))
                }
            } else {
                // pavgb rounds up: take the lost half off again
                let (a, b) = (load(0), load(next));
                _mm_sub_epi8(_mm_avg_epu8(a, b), _mm_and_si128(_mm_xor_si128(a, b), _mm_set1_epi8(1)))
            };
            _mm_storeu_si128(out.add(x * 4) as *mut __m128i, r);
            x += 4;
        }
    }
    for x in x..width {
        for c in 0..4 {
            let p = inp.add(x * instep + c);
            let mut sum = *p as u32;
            if HALFWIDTH {
                sum += *p.add(4) as u32;
            }
            if HALFHEIGHT {
                sum += *p.add(next) as u32;
                if HALFWIDTH {
                    sum += *p.add(next + 4) as u32;
                }
            }
            *out.add(x * 4 + c) = (sum >> (HALFWIDTH as u32 + HALFHEIGHT as u32)) as u8;
        }
    }
}

/// Image_MipReduce32: halves each of width and height that is above its target. The last column or row of an odd
/// size is dropped.
///
/// # Safety
/// `inp` valid for width * height pixels of 4 bytes, `out` for the result; `out` may equal `inp`. The size
/// pointers are valid.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_image_mipreduce32(inp: *const u8, out: *mut u8, width: *mut c_int, height: *mut c_int, depth: *mut c_int, destwidth: c_int, destheight: c_int, destdepth: c_int) {
    if *depth != 1 || destdepth != 1 {
        print("Image_Resample: 3D resampling not supported\n");
        for (size, dest) in [(width, destwidth), (height, destheight), (depth, destdepth)] {
            if *size > dest {
                *size >>= 1;
            }
        }
        return;
    }
    let (halfwidth, halfheight) = (*width > destwidth, *height > destheight);
    if !halfwidth && !halfheight {
        return print("Image_MipReduce: desired size already achieved\n");
    }
    let inrow = (*width).max(0) as usize * 4;
    if halfwidth {
        *width >>= 1;
    }
    if halfheight {
        *height >>= 1;
    }
    let (w, h) = ((*width).max(0) as usize, (*height).max(0) as usize);
    for y in 0..h {
        let o = out.add(y * w * 4);
        match (halfwidth, halfheight) {
            (true, true) => box_row::<true, true>(inp.add(y * 2 * inrow), inrow, o, w),
            (true, false) => box_row::<true, false>(inp.add(y * inrow), 0, o, w),
            _ => box_row::<false, true>(inp.add(y * 2 * inrow), inrow, o, w),
        }
    }
}
