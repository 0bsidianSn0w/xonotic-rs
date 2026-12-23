// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_shared.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Mod_LoadSkinFiles: the lines of one .skin file (the engine opens the files). Sample:
//!
//! ```text
//! U_bodyBox,models/players/Legoman/BikerA2.tga
//! U_armor,common/nodraw
//! tag_weapon,
//! replace "mesh name" "shader name"
//! ```

use super::{strlcpy, text, Reader};
use crate::sys::Con_Printf;
use core::ffi::{c_char, c_int, c_uint, c_void, CStr};

const WORDS: usize = 10;
/// MAX_QPATH
const WORDLENGTH: usize = 128;
/// The words of a line. They stay from line to line and file to file: "mesh," gets the shader name of an earlier line.
pub type Words = [[c_char; WORDLENGTH]; WORDS];

/// skinfileitem_t
#[repr(C)]
pub struct Item {
    pub next: *mut Item,
    pub name: [c_char; WORDLENGTH],
    pub replacement: [c_char; WORDLENGTH],
}

/// skinfile_t
#[repr(C)]
pub struct SkinFile {
    pub next: *mut SkinFile,
    pub items: *mut Item,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Item>() == 264 && size_of::<SkinFile>() == 16);

extern "C" {
    /// Mem_Alloc(pool, size): zeroed
    fn xrs_mem_alloc(pool: *mut c_void, size: usize) -> *mut c_void;
}

const FUNC: &CStr = c"Mod_LoadSkinFiles";

/// Adds the replacements of the file `data` to `skinfile`, allocated from `pool`. `modelname`, `index` (which skin)
/// and `loading` (developer_loading) are for messages.
///
/// # Safety
/// `data` and `modelname` are NUL-terminated; `token` and `token_len` are com_token (TOKEN_SIZE bytes) and
/// com_token_len; `word` was zeroed before the first file.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_mod_skinfile(data: *const c_char, skinfile: &mut SkinFile, word: &mut Words, pool: *mut c_void, modelname: *const c_char, index: c_int, loading: bool, token: *mut c_char, token_len: *mut c_uint) {
    let mut r = Reader::new(data, token, token_len);
    let mut add = |name: &[c_char; WORDLENGTH], replacement: &[c_char; WORDLENGTH]| {
        if loading {
            Con_Printf(c"Mod_LoadSkinFiles: parsed mesh \"%s\" shader replacement \"%s\"\n".as_ptr(), name.as_ptr(), replacement.as_ptr());
        }
        let item = xrs_mem_alloc(pool, size_of::<Item>()) as *mut Item;
        (*item).next = skinfile.items;
        skinfile.items = item;
        super::copy_str(&mut (*item).name, text(name));
        super::copy_str(&mut (*item).replacement, text(replacement));
    };
    let mut line: c_int = -1;
    while r.word_or_line() {
        line = line.wrapping_add(1);
        if r.is(b'\n') {
            continue;
        }
        let mut words = 0;
        let mut overflow = false;
        loop {
            if words < WORDS {
                strlcpy(&mut word[words], r.token(), FUNC, line!());
                words += 1;
            } else {
                overflow = true;
            }
            if !r.word_or_line() || r.is(b'\n') {
                break;
            }
        }
        if overflow {
            Con_Printf(c"Mod_LoadSkinFiles: parsing error in file \"%s_%i.skin\" on line #%i: line with too many statements, skipping\n".as_ptr(), modelname, index, line);
        } else if text(&word[0]) == b"replace" {
            if words == 3 {
                add(&word[1], &word[2]);
            } else {
                Con_Printf(c"Mod_LoadSkinFiles: parsing error in file \"%s_%i.skin\" on line #%i: wrong number of parameters to command \"%s\", see documentation in DP_GFX_SKINFILES extension in dpextensions.qc\n".as_ptr(), modelname, index, line, word[0].as_ptr());
            }
        } else if words >= 2 && text(&word[0]).starts_with(b"tag_") {
            // tag name, like "tag_weapon,": not used for anything (not even in Quake3)
        } else if words >= 2 && text(&word[1]) == b"," {
            // mesh shader name, like "U_RArm,models/players/Legoman/BikerA1.tga"
            add(&word[0], &word[2]);
        } else {
            Con_Printf(c"Mod_LoadSkinFiles: parsing error in file \"%s_%i.skin\" on line #%i: does not look like tag or mesh specification, or replace command, see documentation in DP_GFX_SKINFILES extension in dpextensions.qc\n".as_ptr(), modelname, index, line);
        }
    }
}
