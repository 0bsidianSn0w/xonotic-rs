// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/snd_main.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The list of known sounds (known_sfx), with an index by name. The C compares a name with every sound in the list,
//! hundreds of them spread over memory, each time QuakeC plays or precaches one. The list and its order stay as they
//! are, for the code that walks it.

use super::Sfx;
use core::ffi::{c_char, c_uint, CStr};
use core::mem::size_of;

const SLOTS: usize = 2048;
/// more sounds than this don't go into the index and are looked for in the list
const MOST: usize = SLOTS * 3 / 4;

/// xrs_sfxindex_t of snd_main.c: open addressing with linear probing; all zero is empty. It holds no memory of its
/// own: S_FindName adds every sound and S_FreeSfx removes it.
#[repr(C)]
pub struct SfxIndex {
    /// 0 for an empty slot
    hashes: [u32; SLOTS],
    sfx: [*mut Sfx; SLOTS],
    len: c_uint,
    /// the list has sounds that aren't in here
    incomplete: c_uint,
}

const _: () = assert!(size_of::<SfxIndex>() == SLOTS * (4 + size_of::<usize>()) + 8);

fn hash(name: &[u8]) -> u32 {
    let h = name.iter().fold(0x811c_9dc5u32, |h, &b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    // the low bits of FNV are the weaker ones, 0 is taken
    (h ^ h >> 15).max(1)
}

impl SfxIndex {
    unsafe fn find(&self, known: *mut Sfx, name: &CStr, h: u32) -> *mut Sfx {
        let mut i = h as usize % SLOTS;
        while self.hashes[i] != 0 {
            if self.hashes[i] == h && CStr::from_ptr((*self.sfx[i]).name.as_ptr()) == name {
                return self.sfx[i];
            }
            i = (i + 1) % SLOTS;
        }
        if self.incomplete != 0 {
            let mut sfx = known;
            while !sfx.is_null() {
                if CStr::from_ptr((*sfx).name.as_ptr()) == name {
                    return sfx;
                }
                sfx = (*sfx).next;
            }
        }
        core::ptr::null_mut()
    }

    fn add(&mut self, sfx: *mut Sfx, h: u32) {
        if self.len as usize >= MOST {
            self.incomplete = 1;
            return;
        }
        let mut i = h as usize % SLOTS;
        while self.hashes[i] != 0 {
            i = (i + 1) % SLOTS;
        }
        self.hashes[i] = h;
        self.sfx[i] = sfx;
        self.len += 1;
    }

    fn remove(&mut self, sfx: *const Sfx, h: u32) {
        let mut i = h as usize % SLOTS;
        while self.sfx[i] as *const Sfx != sfx || self.hashes[i] == 0 {
            if self.hashes[i] == 0 {
                return; // one that didn't fit
            }
            i = (i + 1) % SLOTS;
        }
        // close the gap with later ones that may move there
        let mut next = i;
        loop {
            next = (next + 1) % SLOTS;
            if self.hashes[next] == 0 {
                break;
            }
            let home = self.hashes[next] as usize % SLOTS;
            if (next + SLOTS - home) % SLOTS >= (next + SLOTS - i) % SLOTS {
                self.hashes[i] = self.hashes[next];
                self.sfx[i] = self.sfx[next];
                i = next;
            }
        }
        self.hashes[i] = 0;
        self.sfx[i] = core::ptr::null_mut();
        self.len -= 1;
    }
}

/// The known sound of that name, or null.
///
/// # Safety
/// `index` holds the sounds of the list `known`, `name` is a string
#[no_mangle]
pub unsafe extern "C" fn xrs_sfx_find(index: *const SfxIndex, known: *mut Sfx, name: *const c_char) -> *mut Sfx {
    let name = CStr::from_ptr(name);
    (*index).find(known, name, hash(name.to_bytes()))
}

/// Puts a new sound (all zero) of that name in front of the list `known`.
///
/// # Safety
/// as `xrs_sfx_find`; `name` is shorter than MAX_QPATH and not in the list
#[no_mangle]
pub unsafe extern "C" fn xrs_sfx_add(index: *mut SfxIndex, known: *mut *mut Sfx, sfx: *mut Sfx, name: *const c_char) {
    let name = CStr::from_ptr(name);
    let bytes = name.to_bytes_with_nul();
    let n = bytes.len().min((*sfx).name.len() - 1);
    core::ptr::copy_nonoverlapping(bytes.as_ptr() as *const c_char, (&raw mut (*sfx).name) as *mut c_char, n);
    (*sfx).memsize = size_of::<Sfx>();
    (*sfx).next = *known;
    *known = sfx;
    (*index).add(sfx, hash(name.to_bytes()));
}

/// Takes a sound out of the list `known`; false if it isn't in there.
///
/// # Safety
/// as `xrs_sfx_find`, `sfx` valid
#[no_mangle]
pub unsafe extern "C" fn xrs_sfx_remove(index: *mut SfxIndex, known: *mut *mut Sfx, sfx: *mut Sfx) -> bool {
    let mut link = known;
    while *link != sfx {
        if (*link).is_null() {
            return false;
        }
        link = &raw mut (**link).next;
    }
    *link = (*sfx).next;
    (*index).remove(sfx, hash(CStr::from_ptr((*sfx).name.as_ptr()).to_bytes()));
    if (*known).is_null() {
        (*index).incomplete = 0;
    }
    true
}
