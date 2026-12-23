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

//! Mod_FrameGroupify_ParseGroups: .framegroups files, one animation per line (start, length, and optionally frames
//! per second, loop flag and name).

use super::number::parse_double;
use super::{strlcpy, Reader};
use crate::sys::Con_Printf;
use core::ffi::{c_char, c_int, c_uint, c_void};
use core::ptr::null;

extern "C" {
    fn atoi(s: *const c_char) -> c_int;
}

/// mod_framegroupify_parsegroups_t; the name is null if there is none
pub type Callback = unsafe extern "C" fn(i: c_uint, start: c_int, len: c_int, fps: f32, loop_: bool, name: *const c_char, pass: *mut c_void);

/// Calls `cb`, if any, for every animation of the text and returns how many there are.
///
/// # Safety
/// `text` is null or NUL-terminated; `token` and `token_len` are com_token (TOKEN_SIZE bytes) and com_token_len.
#[no_mangle]
pub unsafe extern "C" fn xrs_mod_framegroups(text: *const c_char, cb: Option<Callback>, pass: *mut c_void, token: *mut c_char, token_len: *mut c_uint) -> c_int {
    let mut r = Reader::new(text, token, token_len);
    let mut i: c_uint = 0;
    while !r.p.is_null() {
        // REQUIRED: start
        if !r.simple() {
            break;
        }
        if r.is(b'\n') {
            continue; // empty line
        }
        let start = atoi(r.token_ptr());
        // REQUIRED: length
        if !r.simple() || r.is(b'\n') {
            Con_Printf(c"framegroups file: missing number of frames\n".as_ptr());
            continue;
        }
        let len = atoi(r.token_ptr());
        // the rest is optional: `more` while the line has another token
        let mut more = r.simple() && !r.is(b'\n');
        let mut fps = 20.0;
        if more {
            fps = parse_double(r.token_ptr()) as f32;
            more = r.simple() && !r.is(b'\n');
        }
        let mut loop_ = true;
        if more {
            loop_ = atoi(r.token_ptr()) != 0;
            more = r.simple() && !r.is(b'\n');
        }
        let mut name = [0 as c_char; 64];
        if more {
            strlcpy(&mut name, r.token(), c"Mod_FrameGroupify_ParseGroups", line!());
            more = r.simple() && !r.is(b'\n');
        }
        // unsupported tokens
        while more {
            more = r.simple() && !r.is(b'\n');
        }
        if let Some(cb) = cb {
            cb(i, start, len, fps, loop_, if name[0] != 0 { name.as_ptr() } else { null() }, pass);
        }
        i += 1;
    }
    i as c_int
}
