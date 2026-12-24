// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/snd_mem.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! S_LoadSound: the files a sound may come from. And the size of a ring buffer.

use super::{Format, Sfx};
use core::ffi::{c_char, c_uint, CStr};

/// S_LoadWavFile, OGG_LoadVorbisFile, XMP_LoadModFile
pub type Loader = unsafe extern "C" fn(*const c_char, *mut Sfx) -> bool;

/// "sound/", MAX_QPATH and room to spare
struct Path {
    text: [u8; 128 + 16],
    len: usize,
}

impl Path {
    fn new(prefix: &[u8], name: &[u8]) -> Path {
        let mut p = Path { text: [0; 128 + 16], len: 0 };
        for &b in prefix.iter().chain(name).take(p.text.len() - 1) {
            p.text[p.len] = b;
            p.len += 1;
        }
        p
    }

    fn has_extension(&self, ext: &[u8; 4]) -> bool {
        self.text[..self.len].last_chunk::<4>().is_some_and(|e| e.eq_ignore_ascii_case(ext))
    }

    unsafe fn load(&self, loader: Loader, sfx: *mut Sfx) -> bool {
        loader(self.text.as_ptr() as *const c_char, sfx)
    }

    /// foo.wav: tries foo.wav, then foo.ogg; foo.ogg: only that; foo.mod: only that, if there's a loader for it
    unsafe fn try_loaders(&mut self, sfx: *mut Sfx, wav: Loader, ogg: Loader, module: Option<Loader>) -> bool {
        if self.has_extension(b".wav") {
            if self.load(wav, sfx) {
                return true;
            }
            self.text[self.len - 3..self.len].copy_from_slice(b"ogg");
        }
        if self.has_extension(b".ogg") {
            return self.load(ogg, sfx);
        }
        match module {
            Some(module) if self.len >= 1 => self.load(module, sfx),
            _ => false,
        }
    }
}

/// Loads a sound from the first file that works: below sound/ if its name doesn't start with that, then by its name
/// as it is.
///
/// # Safety
/// `sfx` valid, the loaders as snd_mem.c passes them
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_load(sfx: *mut Sfx, wav: Loader, ogg: Loader, module: Option<Loader>) -> bool {
    let name = CStr::from_ptr((*sfx).name.as_ptr()).to_bytes();
    let below = name.first_chunk::<6>().is_some_and(|p| p.eq_ignore_ascii_case(b"sound/"));
    let mut path = Path::new(b"", name);
    // LadyHavoc: if the sound filename does not begin with sound/, try adding it
    (!below && Path::new(b"sound/", name).try_loaders(sfx, wav, ogg, module)) || path.try_loaders(sfx, wav, ogg, module)
}

/// Snd_CreateRingBuffer: the size in bytes of a ring buffer of `*frames` frames; if that is 0 it's set to half a
/// second.
///
/// # Safety
/// valid pointers
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_ring_size(format: *const Format, frames: *mut c_uint) -> usize {
    let f = &*format;
    if *frames == 0 {
        *frames = f.speed.wrapping_add(1) / 2;
    }
    *frames as usize * f.width as usize * f.channels as usize
}
