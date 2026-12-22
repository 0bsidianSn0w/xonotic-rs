// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/snd_mix.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The four mixing loops of S_MixToBuffer: mono or stereo sound, to two or to eight speakers.

use super::Frame;

/// Adds a sound to `paint`. `frac` and `step` are 16.16 fixed point; output frame i interpolates between source
/// frames p and p + 1 for p = (frac + i * step) >> 16.
pub fn mix(paint: &mut [Frame], fetch: &[f32], stereo: bool, vol: &[f32; 8], surround: bool, frac: u32, step: u32) {
    // Positions only grow, so if the last one is inside, all are. One check here instead of one per sample.
    // (Never fails for S_MixToBuffer's fetches: it fetches up to floor(position + (count - 1) * speed) + 1 in
    // double, and frac and step are rounded down from the same position and speed.)
    let Some(last) = paint.len().checked_sub(1) else { return };
    let last = frac as u64 + last as u64 * step as u64;
    if last > u32::MAX as u64 || ((last >> 16) as usize + 2) << stereo as u32 > fetch.len() {
        return;
    }
    // SAFETY: checked above, for every frame of `paint`
    unsafe {
        match (stereo, surround) {
            (false, false) => run::<false, false>(paint, fetch, vol, frac, step),
            (false, true) => run::<false, true>(paint, fetch, vol, frac, step),
            (true, false) => run::<true, false>(paint, fetch, vol, frac, step),
            (true, true) => run::<true, true>(paint, fetch, vol, frac, step),
        }
    }
}

/// # Safety
/// the source frames of all positions are inside `fetch`
unsafe fn run<const STEREO: bool, const SURROUND: bool>(paint: &mut [Frame], fetch: &[f32], vol: &[f32; 8], frac: u32, step: u32) {
    #[cfg(target_arch = "x86_64")]
    let (paint, frac) = {
        let (blocks, rest) = paint.as_chunks_mut::<4>();
        let next = if step == 0x10000 { sse2::blocks::<STEREO, SURROUND, true>(blocks, fetch, vol, frac, step) } else { sse2::blocks::<STEREO, SURROUND, false>(blocks, fetch, vol, frac, step) };
        (rest, next)
    };
    scalar::<STEREO, SURROUND>(paint, fetch, vol, frac, step);
}

/// the C's loops
fn scalar<const STEREO: bool, const SURROUND: bool>(paint: &mut [Frame], fetch: &[f32], vol: &[f32; 8], mut pos: u32, step: u32) {
    for out in paint {
        let l1 = (pos & 0xFFFF) as f32 * (1.0 / 65536.0);
        let l0 = 1.0 - l1;
        let p = (pos >> 16) as usize;
        let (left, right) = if STEREO {
            let Some(&[a, b, c, d]) = fetch.get(p * 2..).and_then(|f| f.first_chunk()) else { return };
            (a * l0 + c * l1, b * l0 + d * l1)
        } else {
            let Some(&[a, b]) = fetch.get(p..).and_then(|f| f.first_chunk()) else { return };
            let s = a * l0 + b * l1;
            (s, s)
        };
        out[0] += left * vol[0];
        out[1] += right * vol[1];
        if SURROUND {
            // front center and LFE get the average of a stereo sound
            let mid = if STEREO { (left + right) * 0.5 } else { left };
            out[2] += left * vol[2];
            out[3] += right * vol[3];
            out[4] += mid * vol[4];
            out[5] += mid * vol[5];
            out[6] += left * vol[6];
            out[7] += right * vol[7];
        }
        pos = pos.wrapping_add(step);
    }
}

#[cfg(target_arch = "x86_64")]
mod sse2 {
    use super::Frame;
    use core::arch::x86_64::*;

    /// two floats into the low half
    #[inline(always)]
    unsafe fn load2(p: *const f32) -> __m128 {
        _mm_castpd_ps(_mm_load_sd(p as *const f64))
    }

    /// Mixes four frames at a time; returns the position after them. UNIT: the step is exactly one source frame
    /// (a sound at the output's rate and normal pitch, the usual case), so the source is read contiguously.
    ///
    /// # Safety
    /// the source frames of all positions are inside `fetch`
    pub unsafe fn blocks<const STEREO: bool, const SURROUND: bool, const UNIT: bool>(blocks: &mut [[Frame; 4]], fetch: &[f32], vol: &[f32; 8], frac: u32, step: u32) -> u32 {
        let fetch = fetch.as_ptr();
        let vol_lo = _mm_loadu_ps(vol.as_ptr());
        let vol_hi = _mm_loadu_ps(vol.as_ptr().add(4));
        let vol_front = _mm_movelh_ps(vol_lo, vol_lo);
        let one = _mm_set1_ps(1.0);
        let step4 = step.wrapping_mul(4);
        let mut pos = frac;
        let mut posv = _mm_set_epi32(step.wrapping_mul(3).wrapping_add(frac) as i32, step.wrapping_mul(2).wrapping_add(frac) as i32, step.wrapping_add(frac) as i32, frac as i32);
        let step4v = _mm_set1_epi32(step4 as i32);
        for out in blocks {
            // positions stay below 2^32, checked by the caller; past the last frame they may wrap, unused
            let at = |i: u32| (pos.wrapping_add(step.wrapping_mul(i)) >> 16) as usize;
            // below 65536, so exact as floats
            let l1 = _mm_mul_ps(_mm_cvtepi32_ps(_mm_and_si128(posv, _mm_set1_epi32(0xFFFF))), _mm_set1_ps(1.0 / 65536.0));
            let l0 = _mm_sub_ps(one, l1);

            // the four frames' samples as left, right, left, right (frames 0 and 1, frames 2 and 3)
            let (s01, s23);
            if STEREO {
                let (a01, b01, a23, b23);
                if UNIT {
                    let p = fetch.add(at(0) * 2);
                    a01 = _mm_loadu_ps(p);
                    b01 = _mm_loadu_ps(p.add(2));
                    a23 = _mm_loadu_ps(p.add(4));
                    b23 = _mm_loadu_ps(p.add(6));
                } else {
                    let load = |i: u32| _mm_loadu_ps(fetch.add(at(i) * 2));
                    let (q0, q1, q2, q3) = (load(0), load(1), load(2), load(3));
                    a01 = _mm_movelh_ps(q0, q1);
                    b01 = _mm_movehl_ps(q1, q0);
                    a23 = _mm_movelh_ps(q2, q3);
                    b23 = _mm_movehl_ps(q3, q2);
                }
                s01 = _mm_add_ps(_mm_mul_ps(a01, _mm_unpacklo_ps(l0, l0)), _mm_mul_ps(b01, _mm_unpacklo_ps(l1, l1)));
                s23 = _mm_add_ps(_mm_mul_ps(a23, _mm_unpackhi_ps(l0, l0)), _mm_mul_ps(b23, _mm_unpackhi_ps(l1, l1)));
            } else {
                let (a, b);
                if UNIT {
                    let p = fetch.add(at(0));
                    a = _mm_loadu_ps(p);
                    b = _mm_loadu_ps(p.add(1));
                } else {
                    let load = |i: u32| load2(fetch.add(at(i)));
                    let q01 = _mm_movelh_ps(load(0), load(1));
                    let q23 = _mm_movelh_ps(load(2), load(3));
                    a = _mm_shuffle_ps::<0b10_00_10_00>(q01, q23);
                    b = _mm_shuffle_ps::<0b11_01_11_01>(q01, q23);
                }
                let s = _mm_add_ps(_mm_mul_ps(a, l0), _mm_mul_ps(b, l1));
                s01 = _mm_unpacklo_ps(s, s);
                s23 = _mm_unpackhi_ps(s, s);
            }

            let [o0, o1, o2, o3] = out;
            if SURROUND {
                let paint = |o: &mut Frame, lr: __m128| {
                    // left, right, left, right for the first four speakers; center, LFE, left, right after them
                    let hi = if STEREO {
                        let rl = _mm_shuffle_ps::<0b10_11_00_01>(lr, lr);
                        let mid = _mm_mul_ps(_mm_add_ps(lr, rl), _mm_set1_ps(0.5));
                        _mm_shuffle_ps::<0b11_10_01_00>(mid, lr)
                    } else {
                        lr
                    };
                    let p = o.as_mut_ptr();
                    _mm_storeu_ps(p, _mm_add_ps(_mm_loadu_ps(p), _mm_mul_ps(lr, vol_lo)));
                    _mm_storeu_ps(p.add(4), _mm_add_ps(_mm_loadu_ps(p.add(4)), _mm_mul_ps(hi, vol_hi)));
                };
                paint(o0, _mm_movelh_ps(s01, s01));
                paint(o1, _mm_movehl_ps(s01, s01));
                paint(o2, _mm_movelh_ps(s23, s23));
                paint(o3, _mm_movehl_ps(s23, s23));
            } else {
                let paint = |a: &mut Frame, b: &mut Frame, lr: __m128| {
                    let (a, b) = (a.as_mut_ptr(), b.as_mut_ptr());
                    let sum = _mm_add_ps(_mm_movelh_ps(load2(a), load2(b)), _mm_mul_ps(lr, vol_front));
                    _mm_storel_pd(a as *mut f64, _mm_castps_pd(sum));
                    _mm_storeh_pd(b as *mut f64, _mm_castps_pd(sum));
                };
                paint(o0, o1, s01);
                paint(o2, o3, s23);
            }
            pos = pos.wrapping_add(step4);
            posv = _mm_add_epi32(posv, step4v);
        }
        pos
    }
}
