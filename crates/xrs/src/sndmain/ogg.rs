// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2003-2005 Mathieu Olivier
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/snd_ogg.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Ogg Vorbis sounds, apart from the decoding: libvorbisfile is loaded and opened by snd_ogg.c, which passes its
//! functions. Loop points and ReplayGain from the tags, reading the file from memory, and the buffer of decoded
//! samples each streaming channel has.

use super::wav::floats16;
use core::ffi::{c_char, c_int, c_long, c_uint, c_void, CStr};
use core::mem::{offset_of, size_of};

extern "C" {
    fn atof(s: *const c_char) -> f64;
}

/// vorbis_comment_query
pub type Query = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> *const c_char;
/// ov_pcm_seek
pub type Seek = unsafe extern "C" fn(*mut c_void, i64) -> c_int;
/// ov_read(vf, buffer, length, bigendianp, word, sgned, bitstream)
pub type Read = unsafe extern "C" fn(*mut c_void, *mut c_char, c_int, c_int, c_int, c_int, *mut c_int) -> c_long;

/// ov_decode_t: a file in memory
#[repr(C)]
pub struct MemoryFile {
    buffer: *const u8,
    ind: i64,
    buffsize: i64,
}

/// STREAM_BUFFERSIZE*4
const BUFFER: usize = 16384 * 4;

/// the part of ogg_stream_perchannel_t behind the decoder's state
#[repr(C)]
pub struct Stream {
    bitstream: c_int,
    firstframe: c_int,
    numframes: c_int,
    buffer: [u8; BUFFER],
}

const _: () = {
    assert!(size_of::<Stream>() == 12 + BUFFER && offset_of!(Stream, buffer) == 12);
    assert!(size_of::<MemoryFile>() == 24);
};

/// ovcb_read: like fread, whole elements only
///
/// # Safety
/// `file` a `MemoryFile` with its position inside, `out` has space for `size * count` bytes
#[no_mangle]
pub unsafe extern "C" fn xrs_ogg_file_read(out: *mut c_void, size: usize, count: usize, file: *mut c_void) -> usize {
    let file = &mut *(file as *mut MemoryFile);
    if size == 0 {
        return 0;
    }
    let count = count.min((file.buffsize - file.ind) as usize / size);
    core::ptr::copy_nonoverlapping(file.buffer.add(file.ind as usize), out as *mut u8, count * size);
    file.ind += (count * size) as i64;
    count
}

/// ovcb_seek: like fseek, but not to outside the file
///
/// # Safety
/// `file` a `MemoryFile`
#[no_mangle]
pub unsafe extern "C" fn xrs_ogg_file_seek(file: *mut c_void, offset: i64, whence: c_int) -> c_int {
    let file = &mut *(file as *mut MemoryFile);
    let base = match whence {
        0 => 0,             // SEEK_SET
        1 => file.ind,      // SEEK_CUR
        2 => file.buffsize, // SEEK_END
        _ => return -1,
    };
    match base.checked_add(offset) {
        Some(to) if (0..=file.buffsize).contains(&to) => {
            file.ind = to;
            0
        }
        _ => -1,
    }
}

/// OGG_DecodeTags: loop points (`start` and `length` are both `numsamples` if there are none) and ReplayGain.
///
/// # Safety
/// `query` works on `vc` (or that is null), the other pointers are valid
#[no_mangle]
pub unsafe extern "C" fn xrs_ogg_tags(vc: *mut c_void, query: Query, numsamples: c_uint, start: *mut c_uint, length: *mut c_uint, peak: *mut f64, gaindb: *mut f64) {
    (*start, *length, *peak, *gaindb) = (numsamples, numsamples, 0.0, 0.0);
    if vc.is_null() {
        return;
    }
    let tag = |name: &CStr| {
        let text = query(vc, name.as_ptr(), 0);
        (!text.is_null()).then(|| atof(text))
    };
    // fits an unsigned int, a NaN gives 0
    let bound = |x: f64| if x >= 0.0 { x.min(numsamples as f64) as c_uint } else { 0 };

    if let Some(x) = tag(c"REPLAYGAIN_TRACK_PEAK") {
        *peak = x;
    }
    if let Some(x) = tag(c"REPLAYGAIN_TRACK_GAIN") {
        *gaindb = x;
    }

    let mut end = None;
    let mut len = None;
    let begin = if let Some(x) = tag(c"LOOP_START") {
        // DarkPlaces, and some Japanese app
        end = tag(c"LOOP_END");
        if end.is_none() {
            len = tag(c"LOOP_LENGTH");
        }
        x
    } else if let Some(x) = tag(c"LOOPSTART") {
        // RPG Maker VX
        len = tag(c"LOOPLENGTH");
        if len.is_none() {
            end = tag(c"LOOPEND");
        }
        x
    } else if let Some(x) = tag(c"LOOPPOINT") {
        x // Sonic Robo Blast 2
    } else {
        return;
    };
    let begin = bound(begin);
    *start = begin;
    if let Some(end) = end {
        *length = bound(end);
    } else if let Some(len) = len {
        *length = bound(begin as f64 + len);
    }
}

/// The volume factor and peak of a sound with ReplayGain tags. Returns 0 if it has none, else 1. (Not a bool: rustc
/// 1.99 with LLVM 23.1 returns the bits of the float comparison for `true`, 0xffffffff, where C relies on a 1.)
///
/// # Safety
/// valid pointers
#[no_mangle]
pub unsafe extern "C" fn xrs_ogg_replaygain(peak: f64, gaindb: f64, volume_mult: *mut f32, volume_peak: *mut f32) -> c_int {
    // also for a NaN
    if peak == 0.0 && gaindb == 0.0 {
        return 0;
    }
    let most = 1.0 / peak;
    let gain = (gaindb * 0.05f32 as f64 * core::f64::consts::LN_10).exp();
    *volume_mult = if most < gain { most } else { gain } as f32;
    // if peak is not defined, we won't trust it
    *volume_peak = if peak != 0.0 { peak as f32 } else { 1.0 };
    1
}

/// The size of a sound decoded to 16 bits, or -1 if it doesn't fit 32 bits: the C allocates what is left of it and
/// the mixer then reads past the end.
#[no_mangle]
pub extern "C" fn xrs_ogg_decoded_size(frames: c_uint, channels: c_uint) -> i64 {
    let size = frames as i64 * channels as i64 * 2;
    if size > c_uint::MAX as i64 { -1 } else { size }
}

/// what decoding needs
struct Decoder {
    vf: *mut c_void,
    seek: Seek,
    read: Read,
}

impl Stream {
    /// at most a buffer full of frames of `f` bytes
    unsafe fn get(&mut self, d: &Decoder, f: usize, first: c_int, out: &mut [f32]) {
        let count = (out.len() * 2 / f) as c_int;
        // seek if the request is before the current buffer (loop back)
        // seek if the request starts beyond the current buffer by at least one frame (channel was zero volume for a while)
        // do not seek if the request overlaps the buffer end at all (expected behavior)
        if self.firstframe > first || self.firstframe.wrapping_add(self.numframes) < first {
            // we expect to decode forward from here so this will be our new buffer start
            self.firstframe = first;
            self.numframes = 0;
            if (d.seek)(d.vf, first as i64) != 0 {
                // LadyHavoc: we can't Con_Printf here, not thread safe...
                return;
            }
        }

        // decompress the file as needed
        if first.wrapping_add(count) > self.firstframe.wrapping_add(self.numframes) {
            // first slide the buffer back, discarding any data preceding the range we care about
            let offset = first - self.firstframe;
            let kept = (self.numframes - offset) as usize * f;
            self.buffer.copy_within(offset as usize * f..offset as usize * f + kept, 0);
            self.firstframe = first;
            // decompress as much as we can fit in the buffer
            let space = BUFFER - kept;
            let mut done = 0;
            while done < space {
                let to = self.buffer.as_mut_ptr().add(kept + done) as *mut c_char;
                let ret = (d.read)(d.vf, to, (space - done) as c_int, cfg!(target_endian = "big") as c_int, 2, 1, &mut self.bitstream);
                if ret <= 0 {
                    break;
                }
                done += ret as usize;
            }
            // Clear the missing space if any. (The C does this without counting what it kept, so at the end of the
            // file it clears some of that instead. It is heard, so it stays.)
            if done < space {
                self.buffer[done..space].fill(0);
            }
            // we now have more data in the buffer
            self.numframes = ((kept + done) / f) as c_int;
        }

        // convert the sample format for the caller
        let from = (first - self.firstframe) as usize * f;
        floats16(out, self.buffer[from..].as_chunks::<2>().0);
    }
}

/// OGG_GetSamplesFloat for a channel that has its decoder: `count` frames from `first` on. Called by the mixer.
///
/// # Safety
/// `stream` and `vf` belong to one ogg_stream_perchannel_t and `seek` and `read` work on `vf`; `out` has space for the
/// samples
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_ogg_samples(stream: *mut Stream, vf: *mut c_void, seek: Seek, read: Read, channels: c_int, first: c_int, count: c_int, out: *mut f32) {
    if count <= 0 || !(1..=2).contains(&channels) {
        return;
    }
    let (stream, d) = (&mut *stream, Decoder { vf, seek, read });
    let mut first = first;
    // if the request is too large for our buffer, loop...
    for part in core::slice::from_raw_parts_mut(out, count as usize * channels as usize).chunks_mut(BUFFER / 2) {
        stream.get(&d, 2 * channels as usize, first, part);
        first = first.wrapping_add((part.len() / channels as usize) as c_int);
    }
}
