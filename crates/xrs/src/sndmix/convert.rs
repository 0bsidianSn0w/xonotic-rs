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

//! S_ConvertPaintBuffer: float samples to the output format, interleaved.

use super::Frame;
use core::ffi::c_int;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;

/// One output format of B bytes a sample
pub trait Format<const B: usize, const B8: usize> {
    /// whether mono output is the average of the two front speakers, or the first alone
    const MONO: bool;
    /// one sample; `mono`: `x` is the sum of both front speakers
    fn one(x: f32, mono: bool) -> [u8; B];
    /// eight samples, in the same way
    #[cfg(target_arch = "x86_64")]
    fn eight(a: __m128, b: __m128, mono: bool) -> [u8; B8];
}

/// The C's float to int cast as the target compiles it: x86 gives the lowest int for NaN and anything out of
/// range (so a sample far too loud flips to the lowest value there); arm64 saturates, as Rust's cast does.
#[inline(always)]
fn to_int(x: f32) -> i32 {
    if cfg!(any(target_arch = "x86", target_arch = "x86_64")) && !(-2147483648.0..2147483648.0).contains(&x) {
        return i32::MIN;
    }
    x as i32
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn to_ints(a: __m128, b: __m128, scale: f32) -> (__m128i, __m128i) {
    unsafe {
        let scale = _mm_set1_ps(scale);
        (_mm_cvttps_epi32(_mm_mul_ps(a, scale)), _mm_cvttps_epi32(_mm_mul_ps(b, scale)))
    }
}

/// 32-bit float: copied unchanged
pub struct F32;
impl Format<4, 32> for F32 {
    const MONO: bool = false;
    #[inline(always)]
    fn one(x: f32, _: bool) -> [u8; 4] {
        x.to_ne_bytes()
    }
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    fn eight(a: __m128, b: __m128, _: bool) -> [u8; 32] {
        // SAFETY: plain data of the same size
        unsafe { core::mem::transmute([a, b]) }
    }
}

/// signed 16-bit
pub struct S16;
impl S16 {
    #[inline(always)]
    fn scale(mono: bool) -> f32 {
        if mono { 16384.0 } else { 32768.0 }
    }
}
impl Format<2, 16> for S16 {
    const MONO: bool = true;
    #[inline(always)]
    fn one(x: f32, mono: bool) -> [u8; 2] {
        (to_int(x * Self::scale(mono)).clamp(-32768, 32767) as i16).to_ne_bytes()
    }
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    fn eight(a: __m128, b: __m128, mono: bool) -> [u8; 16] {
        let (a, b) = to_ints(a, b, Self::scale(mono));
        // packs clamps to 16 bits. SAFETY: plain data of the same size
        unsafe { core::mem::transmute(_mm_packs_epi32(a, b)) }
    }
}

/// unsigned 8-bit, 128 is silence
pub struct U8;
impl U8 {
    #[inline(always)]
    fn scale(mono: bool) -> f32 {
        if mono { 64.0 } else { 128.0 }
    }
}
impl Format<1, 8> for U8 {
    const MONO: bool = true;
    #[inline(always)]
    fn one(x: f32, mono: bool) -> [u8; 1] {
        [to_int(x * Self::scale(mono)).wrapping_add(128).clamp(0, 255) as u8]
    }
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    fn eight(a: __m128, b: __m128, mono: bool) -> [u8; 8] {
        let (a, b) = to_ints(a, b, Self::scale(mono));
        unsafe {
            let center = _mm_set1_epi32(128);
            // clamped to 16 bits, then to 0 to 255
            let w = _mm_packs_epi32(_mm_add_epi32(a, center), _mm_add_epi32(b, center));
            _mm_cvtsi128_si64(_mm_packus_epi16(w, w)).to_ne_bytes()
        }
    }
}

/// `out` holds `channels` samples (of B bytes) for each frame of `paint`; B8 is 8 * B
pub fn convert<F: Format<B, B8>, const B: usize, const B8: usize>(paint: &[Frame], out: &mut [u8], channels: c_int) {
    const { assert!(B8 == B * 8) };
    match channels {
        1 => mono::<F, B, B8>(paint, out),
        2 => stereo::<F, B, B8>(paint, out),
        4 => quad::<F, B, B8>(paint, out),
        6 => surround51::<F, B, B8>(paint, out),
        8 => surround71::<F, B, B8>(paint, out),
        _ => {}
    }
}

/// the first N speakers of each frame, one by one
fn scalar<F: Format<B, B8>, const B: usize, const B8: usize, const N: usize>(paint: &[Frame], out: &mut [u8]) {
    for (o, f) in out.as_chunks_mut::<B>().0.as_chunks_mut::<N>().0.iter_mut().zip(paint) {
        for (o, &x) in o.iter_mut().zip(f) {
            *o = F::one(x, false);
        }
    }
}

/// 7.1
fn surround71<F: Format<B, B8>, const B: usize, const B8: usize>(paint: &[Frame], out: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    for (o, f) in out.as_chunks_mut::<B8>().0.iter_mut().zip(paint) {
        // SAFETY: 8 floats
        *o = unsafe { F::eight(_mm_loadu_ps(f.as_ptr()), _mm_loadu_ps(f.as_ptr().add(4)), false) };
    }
    #[cfg(not(target_arch = "x86_64"))]
    scalar::<F, B, B8, 8>(paint, out);
}

/// 5.1: four frames are three times eight samples
fn surround51<F: Format<B, B8>, const B: usize, const B8: usize>(paint: &[Frame], out: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    let (paint, out) = {
        let (blocks, paint) = paint.as_chunks::<4>();
        let (eights, _) = out.as_chunks_mut::<B8>();
        for ([x, y, z], [f, g, h, i]) in eights.as_chunks_mut::<3>().0.iter_mut().zip(blocks) {
            // two frames as three vectors. SAFETY: floats 0 to 5 of each frame
            let two = |f: &Frame, g: &Frame| unsafe {
                let mid = _mm_loadh_pd(_mm_load_sd(f.as_ptr().add(4) as *const f64), g.as_ptr() as *const f64);
                (_mm_loadu_ps(f.as_ptr()), _mm_castpd_ps(mid), _mm_loadu_ps(g.as_ptr().add(2)))
            };
            let ((a, b, c), (d, e, k)) = (two(f, g), two(h, i));
            *x = F::eight(a, b, false);
            *y = F::eight(c, d, false);
            *z = F::eight(e, k, false);
        }
        let done = blocks.len() * 3 * B8;
        (paint, out.get_mut(done..).unwrap_or_default())
    };
    scalar::<F, B, B8, 6>(paint, out);
}

fn quad<F: Format<B, B8>, const B: usize, const B8: usize>(paint: &[Frame], out: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    let (paint, out) = {
        let (blocks, paint) = paint.as_chunks::<2>();
        let (outs, out) = out.as_chunks_mut::<B8>();
        for (o, [f, g]) in outs.iter_mut().zip(blocks) {
            // SAFETY: 8 floats each
            *o = unsafe { F::eight(_mm_loadu_ps(f.as_ptr()), _mm_loadu_ps(g.as_ptr()), false) };
        }
        (paint, out)
    };
    scalar::<F, B, B8, 4>(paint, out);
}

/// the front speakers of two frames: left, right, left, right
#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn front(f: &Frame, g: &Frame) -> __m128 {
    // SAFETY: the first two floats of each
    unsafe { _mm_castpd_ps(_mm_loadh_pd(_mm_load_sd(f.as_ptr() as *const f64), g.as_ptr() as *const f64)) }
}

fn stereo<F: Format<B, B8>, const B: usize, const B8: usize>(paint: &[Frame], out: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    let (paint, out) = {
        let (blocks, paint) = paint.as_chunks::<4>();
        let (outs, out) = out.as_chunks_mut::<B8>();
        for (o, [f, g, h, i]) in outs.iter_mut().zip(blocks) {
            *o = F::eight(front(f, g), front(h, i), false);
        }
        (paint, out)
    };
    scalar::<F, B, B8, 2>(paint, out);
}

/// one speaker: the integer formats average the two front channels, float takes the first alone, as the C
fn mono<F: Format<B, B8>, const B: usize, const B8: usize>(paint: &[Frame], out: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    let (paint, out) = {
        let (blocks, paint) = paint.as_chunks::<8>();
        let (outs, out) = out.as_chunks_mut::<B8>();
        for (o, [a, b, c, d, e, f, g, h]) in outs.iter_mut().zip(blocks) {
            let four = |a, b, c, d| {
                let (x, y) = (front(a, b), front(c, d));
                unsafe {
                    let left = _mm_shuffle_ps::<0b10_00_10_00>(x, y);
                    if F::MONO { _mm_add_ps(left, _mm_shuffle_ps::<0b11_01_11_01>(x, y)) } else { left }
                }
            };
            *o = F::eight(four(a, b, c, d), four(e, f, g, h), F::MONO);
        }
        (paint, out)
    };
    for (o, f) in out.as_chunks_mut::<B>().0.iter_mut().zip(paint) {
        *o = F::one(if F::MONO { f[0] + f[1] } else { f[0] }, F::MONO);
    }
}
