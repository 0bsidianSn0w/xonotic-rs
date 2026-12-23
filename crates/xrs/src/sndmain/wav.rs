// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/snd_wav.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! WAV files. They come from servers, so every offset and size is checked against the file: where the C reads
//! outside of it (or divides by zero), the file is refused, see `Wav::parse`; except for bytes that make no difference
//! (less than a chunk header at the end of the file, a LIST chunk too short for the marker looked for). Anything the
//! C can play gives the same samples, however odd the header.

use super::{Channel, Printf, Sfx};
use core::ffi::{c_char, c_int, c_uint};

/// what S_LoadWavFile needs to know of a file
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WavInfo {
    pub rate: c_int,
    /// bytes per sample; the C only knows 2, and takes anything else for bytes
    pub width: c_int,
    pub channels: c_int,
    /// negative: not looped
    pub loopstart: c_int,
    /// frames
    pub samples: c_int,
    /// where the samples start in the file
    pub dataofs: c_uint,
    /// size of the samples
    pub size: c_uint,
}

/// why a file isn't used
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refused {
    /// not something the engine plays; it has been said why
    Unsupported,
    /// the C reads or writes out of bounds, or divides by zero
    Broken,
}

struct Wav<'a> {
    /// the file and the zero FS_LoadFile puts behind it, which the C reads as well
    data: &'a [u8],
    /// where chunks end
    end: usize,
}

impl Wav<'_> {
    fn bytes<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        self.data.get(at..)?.first_chunk::<N>().copied()
    }
    fn long(&self, at: usize) -> Option<c_int> {
        self.bytes(at).map(i32::from_le_bytes)
    }
    fn short(&self, at: usize) -> Option<c_int> {
        self.bytes(at).map(|b| i16::from_le_bytes(b) as c_int)
    }

    /// FindNextChunk: the first chunk of that name from `at` on, and where the one after it starts. A chunk that
    /// isn't all in the file ends the search.
    fn find(&self, mut at: usize, name: &[u8; 4]) -> Option<(usize, usize)> {
        while at < self.end {
            let len = usize::try_from(self.long(at + 4)?).ok()?;
            if at + 8 + len > self.end {
                return None;
            }
            // padded to an even size
            let next = at + 8 + ((len + 1) & !1);
            if self.data[at..at + 4] == *name {
                return Some((at, next));
            }
            at = next;
        }
        None
    }

    /// GetWavinfo, without the size
    fn info(&self, name: *const c_char, print: Printf) -> Result<WavInfo, Refused> {
        let say = |text: &core::ffi::CStr| unsafe { print(text.as_ptr()) };
        let need = |v: Option<c_int>| v.ok_or(Refused::Broken);
        let mut info = WavInfo::default();

        let riff = match self.find(0, b"RIFF") {
            Some((at, _)) if self.bytes(at + 8) == Some(*b"WAVE") => at + 12,
            _ => {
                say(c"Missing RIFF/WAVE chunks\n");
                return Ok(info);
            }
        };

        let Some((fmt, _)) = self.find(riff, b"fmt ") else {
            say(c"Missing fmt chunk\n");
            return Ok(info);
        };
        if need(self.short(fmt + 8))? != 1 {
            say(c"Microsoft PCM format only\n");
            return Ok(info);
        }
        info.channels = need(self.short(fmt + 10))?;
        info.rate = need(self.long(fmt + 12))?;
        info.width = need(self.short(fmt + 22))? / 8;

        info.loopstart = -1;
        if let Some((cue, next)) = self.find(riff, b"cue ") {
            info.loopstart = need(self.long(cue + 32))?;
            // if there is a LIST chunk after it, look for a cue length marker. This is not a proper parse, but it
            // works with cooledit... A list too short for one is no reason to refuse the file.
            if let Some((list, _)) = self.find(next, b"LIST") {
                if self.bytes(list + 28) == Some(*b"mark") {
                    let looped = need(self.long(list + 24))?; // samples in loop
                    info.samples = info.loopstart.wrapping_add(looped);
                }
            }
        }

        let Some((data, _)) = self.find(riff, b"data") else {
            say(c"Missing data chunk\n");
            return Ok(info);
        };
        info.dataofs = data as c_uint + 8;
        if info.channels == 0 {
            return Ok(info);
        }
        if info.width == 0 {
            return Err(Refused::Broken);
        }
        let samples = need(self.long(data + 4))? / info.width / info.channels;
        if info.samples == 0 {
            info.samples = samples;
        } else if samples < info.samples {
            unsafe { print(c"Sound %s has a bad loop length\n".as_ptr(), name) };
            info.samples = samples;
        }
        Ok(info)
    }

    fn parse(&self, name: *const c_char, print: Printf) -> Result<WavInfo, Refused> {
        let mut info = self.info(name, print)?;
        // Stereo sounds are allowed (intended for music)
        if !(1..=2).contains(&info.channels) {
            unsafe { print(c"%s has an unsupported number of channels (%i)\n".as_ptr(), name, info.channels) };
            return Err(Refused::Unsupported);
        }
        // The engine keeps the width in 16 bits. The size has to fit an int and the file, and the samples have to be
        // as many as xrs_wav_samples will read.
        let width = info.width as u16;
        let frames = i64::from(info.samples);
        let size = frames * i64::from(width) * i64::from(info.channels);
        let ok = frames >= 0 && size <= i64::from(c_int::MAX) && info.dataofs as usize + size as usize <= self.data.len() && (width != 0 || frames == 0);
        if !ok {
            return Err(Refused::Broken);
        }
        info.size = size as c_uint;
        Ok(info)
    }
}

/// GetWavinfo and the checks of S_LoadWavFile for a loaded file. False if it can't be used; what the user should
/// know about that has been printed.
///
/// # Safety
/// `data`: `size` bytes and a zero, `name` a string, `out` valid
#[no_mangle]
pub unsafe extern "C" fn xrs_wav_info(data: *const u8, size: i64, name: *const c_char, print: Printf, out: *mut WavInfo) -> bool {
    let data = core::slice::from_raw_parts(data, size as usize + 1);
    // the C keeps the size in an int
    let wav = Wav { data, end: usize::try_from(size as c_int).unwrap_or(0) };
    match wav.parse(name, print) {
        Ok(info) => {
            *out = info;
            true
        }
        Err(Refused::Broken) => {
            print(c"%s is a broken WAV file, not loaded\n".as_ptr(), name);
            false
        }
        Err(Refused::Unsupported) => false,
    }
}

/// Converts the samples of a file for the mixer: 16-bit ones to the machine's byte order, others from unsigned to
/// signed bytes.
///
/// # Safety
/// `size` bytes at `src` and `out`
#[no_mangle]
pub unsafe extern "C" fn xrs_wav_convert(out: *mut u8, src: *const u8, size: c_uint, width: c_int) {
    if size == 0 {
        return; // out is null
    }
    let src = core::slice::from_raw_parts(src, size as usize);
    let out = core::slice::from_raw_parts_mut(out, size as usize);
    if width != 2 {
        for (o, i) in out.iter_mut().zip(src) {
            *o = i ^ 0x80;
        }
    } else if cfg!(target_endian = "big") {
        for (o, i) in out.as_chunks_mut::<2>().0.iter_mut().zip(src.as_chunks::<2>().0) {
            *o = [i[1], i[0]];
        }
    } else {
        out.copy_from_slice(src);
    }
}

/// 16-bit samples to floats
#[inline]
pub(super) fn floats16(out: &mut [f32], samples: &[[u8; 2]]) {
    let n = out.len().min(samples.len());
    let (out, samples) = (&mut out[..n], &samples[..n]);
    #[allow(unused_mut)]
    let mut done = 0;
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE2 is always there; reads and writes 16 values from `done`, which are in both slices
    unsafe {
        use core::arch::x86_64::*;
        let scale = _mm_set1_ps(1.0 / 32768.0);
        while done + 16 <= n {
            let (from, to) = (samples.as_ptr().add(done), out.as_mut_ptr().add(done));
            for half in 0..2 {
                let x = _mm_loadu_si128(from.add(half * 8) as *const __m128i);
                // sign extension: the sample goes in the upper half of each number and is shifted down
                let low = _mm_srai_epi32::<16>(_mm_unpacklo_epi16(x, x));
                let high = _mm_srai_epi32::<16>(_mm_unpackhi_epi16(x, x));
                _mm_storeu_ps(to.add(half * 8), _mm_mul_ps(_mm_cvtepi32_ps(low), scale));
                _mm_storeu_ps(to.add(half * 8 + 4), _mm_mul_ps(_mm_cvtepi32_ps(high), scale));
            }
            done += 16;
        }
    }
    for (o, s) in out[done..].iter_mut().zip(&samples[done..]) {
        *o = i16::from_ne_bytes(*s) as f32 * (1.0 / 32768.0);
    }
}

/// 8-bit samples to floats
#[inline]
fn floats8(out: &mut [f32], samples: &[i8]) {
    let n = out.len().min(samples.len());
    let (out, samples) = (&mut out[..n], &samples[..n]);
    #[allow(unused_mut)]
    let mut done = 0;
    #[cfg(target_arch = "x86_64")]
    // SAFETY: as in floats16
    unsafe {
        use core::arch::x86_64::*;
        let scale = _mm_set1_ps(1.0 / 128.0);
        while done + 16 <= n {
            let to = out.as_mut_ptr().add(done);
            let x = _mm_loadu_si128(samples.as_ptr().add(done) as *const __m128i);
            let (low, high) = (_mm_unpacklo_epi8(x, x), _mm_unpackhi_epi8(x, x));
            let quarters = [_mm_unpacklo_epi16(low, low), _mm_unpackhi_epi16(low, low), _mm_unpacklo_epi16(high, high), _mm_unpackhi_epi16(high, high)];
            for (i, q) in quarters.into_iter().enumerate() {
                _mm_storeu_ps(to.add(i * 4), _mm_mul_ps(_mm_cvtepi32_ps(_mm_srai_epi32::<24>(q)), scale));
            }
            done += 16;
        }
    }
    for (o, s) in out[done..].iter_mut().zip(&samples[done..]) {
        *o = *s as f32 * (1.0 / 128.0);
    }
}

/// WAV_GetSamplesFloat: samples of a sound that is in memory. Called by the mixer.
///
/// # Safety
/// The frames from `first` to `first + count` are in the sound; `out` has room for them.
#[no_mangle]
pub unsafe extern "C" fn xrs_wav_samples(_ch: *mut Channel, sfx: *mut Sfx, first: c_int, count: c_int, out: *mut f32) {
    if count <= 0 {
        return;
    }
    let format = &raw const (*sfx).format;
    let channels = (*format).channels as usize;
    let (start, len) = (first as isize * channels as isize, count as usize * channels);
    let out = core::slice::from_raw_parts_mut(out, len);
    let data = (*sfx).fetcher_data;
    if (*format).width == 2 {
        floats16(out, core::slice::from_raw_parts((data as *const [u8; 2]).offset(start), len));
    } else {
        floats8(out, core::slice::from_raw_parts((data as *const i8).offset(start), len));
    }
}
