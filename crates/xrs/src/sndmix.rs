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

//! Sound mixing: the sample loops of engine/snd_mix.c. S_MixToBuffer itself stays in C and calls these once per
//! block of up to 2048 frames: what it does per channel is bookkeeping around engine callbacks (S_LoadSound, the
//! format decoders, S_StopChannel) on structs the main thread changes meanwhile, and costs next to nothing. The
//! filter state stays there too and is passed in, so everything here works on its arguments only.
//!
//! Exact: the same float operations in the same order per sample; only independent samples are computed side by
//! side (SSE2, with scalar code for the rest of a block and for other targets). Runs in the audio callback: no
//! allocation, locks or panics (slices are walked in fixed-size arrays or with checked access).

mod convert;
mod mix;

use core::ffi::{c_int, c_uint};

/// portable_sampleframe_t: one frame of the paint buffer, a sample for each of the SND_LISTENERS speakers
/// (snd_mix.c checks the size)
pub type Frame = [f32; 8];

/// the slice of a C pointer and count; empty if the count isn't positive
///
/// # Safety
/// `count` elements at `p`, not used elsewhere meanwhile
unsafe fn slice_mut<'a, T>(p: *mut T, count: c_int) -> &'a mut [T] {
    if count <= 0 || p.is_null() {
        return &mut [];
    }
    core::slice::from_raw_parts_mut(p, count as usize)
}

/// Resamples `count` frames of a sound (linear interpolation) and adds them to the paint buffer, each speaker at
/// its volume. `indexfrac` (0 to 65535) and `indexfracstep` are the position in the fetched samples and its
/// step per output frame, in 16.16 fixed point. Paints nothing if that would read outside the fetched samples
/// (a negative step; the positions S_MixToBuffer computes otherwise never do) or if the sound is neither mono
/// nor stereo.
///
/// # Safety
/// `paint`: `count` frames. `fetch`: `fetchframes` frames of `channels` samples. `vol`: 8 floats.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_snd_mix(paint: *mut Frame, count: c_int, fetch: *const f32, fetchframes: c_int, channels: c_int, vol: *const [f32; 8], surround: bool, indexfrac: c_int, indexfracstep: c_int) {
    if fetchframes <= 0 || !(1..=2).contains(&channels) || !(0..=0xFFFF).contains(&indexfrac) || indexfracstep < 0 {
        return;
    }
    let fetch = core::slice::from_raw_parts(fetch, fetchframes as usize * channels as usize);
    mix::mix(slice_mut(paint, count), fetch, channels == 2, &*vol, surround, indexfrac as u32, indexfracstep as u32);
}

/// The limiter of S_SoftClipPaintBuffer: divides the samples by the highest level so far, which decays towards
/// 1 with every block. `maxvol` is that level, kept by the caller. Like the C, does no more than the decay for
/// other channel counts than 1, 2, 4, 6 and 8.
///
/// # Safety
/// `paint`: `count` frames; `maxvol` valid
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_softclip(paint: *mut Frame, count: c_int, channels: c_int, speed: c_uint, maxvol: *mut f32) {
    let decayed = *maxvol * (1.0 - count as f32 / (0.4f32 * speed as f32));
    // the C's max(): a NaN stays
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    let m = if 1.0 > decayed { 1.0 } else { decayed };
    let paint = slice_mut(paint, count);
    *maxvol = match channels {
        1 => softclip::<1>(paint, m),
        2 => softclip_stereo(paint, m),
        4 => softclip::<4>(paint, m),
        6 => softclip::<6>(paint, m),
        8 => softclip::<8>(paint, m),
        _ => m,
    };
}

#[inline(always)]
fn softclip_scalar(samples: &mut [f32], maxvol: &mut f32) {
    for x in samples {
        if x.abs() > *maxvol {
            *maxvol = x.abs();
        }
        *x /= *maxvol;
    }
}

/// four samples in playing order: at once if none raises the level (nearly always), else one by one
#[inline(always)]
fn softclip4(x: &mut [f32; 4], maxvol: &mut f32) {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use core::arch::x86_64::*;
        let v = _mm_loadu_ps(x.as_ptr());
        let m = _mm_set1_ps(*maxvol);
        if _mm_movemask_ps(_mm_cmpgt_ps(_mm_andnot_ps(_mm_set1_ps(-0.0), v), m)) == 0 {
            _mm_storeu_ps(x.as_mut_ptr(), _mm_div_ps(v, m));
            return;
        }
    }
    softclip_scalar(x, maxvol);
}

fn softclip<const N: usize>(paint: &mut [Frame], mut maxvol: f32) -> f32 {
    for frame in paint {
        let (used, _) = frame.split_at_mut(const { assert!(N <= 8); N });
        let (fours, rest) = used.as_chunks_mut::<4>();
        for x in fours {
            softclip4(x, &mut maxvol);
        }
        softclip_scalar(rest, &mut maxvol);
    }
    maxvol
}

/// two frames at a time, so that stereo gets the four-wide path too
fn softclip_stereo(paint: &mut [Frame], mut maxvol: f32) -> f32 {
    let (pairs, rest) = paint.as_chunks_mut::<2>();
    for [a, b] in pairs {
        let mut x = [a[0], a[1], b[0], b[1]];
        softclip4(&mut x, &mut maxvol);
        [a[0], a[1], b[0], b[1]] = x;
    }
    softclip::<2>(rest, maxvol)
}

/// S_ConvertPaintBuffer: writes the paint buffer to the output as interleaved floats (`width` 4), 16-bit
/// (2) or unsigned 8-bit samples (anything else). Like the C, writes nothing for other channel counts than 1, 2,
/// 4, 6 and 8.
///
/// # Safety
/// `paint`: `count` frames. `out`: `count` * `channels` samples of the width, any alignment, not overlapping.
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_convert(paint: *const Frame, out: *mut u8, count: c_int, width: c_int, channels: c_int) {
    if count <= 0 || !matches!(channels, 1 | 2 | 4 | 6 | 8) {
        return;
    }
    let bytes = if matches!(width, 2 | 4) { width as usize } else { 1 };
    let paint = core::slice::from_raw_parts(paint, count as usize);
    let out = core::slice::from_raw_parts_mut(out, count as usize * channels as usize * bytes);
    match bytes {
        4 => convert::convert::<convert::F32, 4, 32>(paint, out, channels),
        2 => convert::convert::<convert::S16, 2, 16>(paint, out, channels),
        _ => convert::convert::<convert::U8, 1, 8>(paint, out, channels),
    }
}

/// The new underwater filter strength (S_SetUnderwaterIntensity): moves towards `target` by 4 per second
#[no_mangle]
pub extern "C" fn xrs_snd_underwater_step(intensity: f32, target: f32, frametime: f64) -> f32 {
    // the comparisons are the C's min() and max(), which differ from f32::min and max on NaN
    if intensity < target {
        let i = (intensity as f64 + frametime * 4.0) as f32;
        if i < target { i } else { target }
    } else if intensity > target {
        let i = (intensity as f64 - frametime * 4.0) as f32;
        if i > target { i } else { target }
    } else {
        intensity
    }
}

/// The low-pass filter's coefficient for a strength
#[no_mangle]
pub extern "C" fn xrs_snd_underwater_alpha(intensity: f32) -> f32 {
    /// log(12.f) in double, as the C compiler folds it
    const LOG12: f64 = 2.484_906_649_788_000_4;
    if intensity != 0.0 {
        // f64::exp is the C library's exp, the function the C calls
        (-intensity as f64 * LOG12).exp() as f32
    } else {
        1.0
    }
}

/// S_UnderwaterFilter: a low-pass over the block, or only its last frame into the filter state if the strength
/// is 0. `accum`: the state, one value per speaker.
///
/// # Safety
/// `paint`: `count` frames; `accum`: 8 floats
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_underwater(paint: *mut Frame, count: c_int, intensity: f32, alpha: f32, accum: *mut Frame) {
    let paint = slice_mut(paint, count);
    let accum = &mut *accum;
    if intensity == 0.0 {
        if let Some(last) = paint.last() {
            *accum = *last;
        }
        return;
    }
    // in a local, so the compiler keeps it in two registers through the loop
    let mut a = *accum;
    for frame in paint {
        for (a, x) in a.iter_mut().zip(frame.iter_mut()) {
            *a += alpha * (*x - *a);
            *x = *a;
        }
    }
    *accum = a;
}
