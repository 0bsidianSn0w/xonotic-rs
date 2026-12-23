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

//! Quake 3 shader scripts and the other text helpers of engine/model_shared.c:
//!
//! - `parse`: Mod_LoadQ3Shaders, from script text to shader_t; `table` stores and finds them (Q3Shader_AddToHash,
//!   Mod_LookupQ3Shader); `types` has the mirrors of r_qshader.h
//! - `texture`: Mod_LoadTextureFromQ3Shader, from shader_t to texture_t
//! - `skinfile` (Mod_LoadSkinFiles), `framegroups` (Mod_FrameGroupify_ParseGroups),
//!   `decompile` (Mod_Decompile_OBJ and _SMD), `number` (atof and %f)
//!
//! The scripts come from downloaded maps. The engine does the file access and owns all memory that outlives a call;
//! console messages are the C's, in the same order. One detail differs: dp_strlcpy's truncation warning names the
//! source line, which is the line here.

pub mod decompile;
pub mod framegroups;
pub mod number;
pub mod parse;
pub mod skinfile;
pub mod table;
pub mod texture;
pub mod types;

use crate::msg::token::{parse, Syntax, Token};
use crate::sys::Con_Printf;
use core::ffi::{c_char, c_uint, CStr};
use core::ptr::null;

/// Copies `src` and its terminator to a buffer it fits in. Like memccpy it leaves what follows alone.
#[inline]
pub(crate) fn copy_str(dst: &mut [c_char], src: &[u8]) {
    for (d, s) in dst.iter_mut().zip(src.iter().chain(&[0])) {
        *d = *s as c_char;
    }
}

/// dp_strlcpy: cuts `src` to the buffer, with the engine's warning. Returns the length copied.
#[inline]
pub(crate) unsafe fn strlcpy(dst: &mut [c_char], src: &[u8], func: &CStr, line: u32) -> usize {
    let max = dst.len() - 1;
    copy_str(dst, &src[..src.len().min(max)]);
    if src.len() > max {
        Con_Printf(c"^3%s:%u: src string unterminated or truncated to %lu bytes: \"%s\"\n".as_ptr(), func.as_ptr(), line, max as core::ffi::c_ulong, dst.as_ptr());
        return max;
    }
    src.len()
}

/// the text up to the terminator in a fixed buffer
#[inline]
pub(crate) fn text(s: &[c_char]) -> &[u8] {
    // SAFETY: c_char and u8 have the same layout
    let s = unsafe { core::slice::from_raw_parts(s.as_ptr() as *const u8, s.len()) };
    &s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())]
}

/// A text being read token by token into the engine's com_token.
pub(crate) struct Reader {
    /// null behind the last token
    pub p: *const u8,
    token: *mut u8,
    token_len: *mut c_uint,
    len: usize,
}

impl Reader {
    /// `text` null or NUL-terminated, `token` com_token (TOKEN_SIZE bytes) and `token_len` com_token_len
    pub unsafe fn new(text: *const c_char, token: *mut c_char, token_len: *mut c_uint) -> Reader {
        Reader { p: text as *const u8, token: token as *mut u8, token_len, len: 0 }
    }

    #[inline(always)]
    unsafe fn next(&mut self, syn: Syntax) -> bool {
        let mut out = Token { text: self.token, len: 0 };
        self.p = if self.p.is_null() { null() } else { parse(self.p, syn, &mut out) };
        *self.token.add(out.len) = 0;
        *self.token_len = out.len as c_uint;
        self.len = out.len;
        !self.p.is_null()
    }
    /// COM_ParseToken_QuakeC(&text, false)
    pub unsafe fn word(&mut self) -> bool {
        self.next(Syntax { newlines: false, backslash: true, comments: true, quakec: true })
    }
    /// COM_ParseToken_QuakeC(&text, true)
    pub unsafe fn word_or_line(&mut self) -> bool {
        self.next(Syntax { newlines: true, backslash: true, comments: true, quakec: true })
    }
    /// COM_ParseToken_Simple(&text, true, false, true)
    pub unsafe fn simple(&mut self) -> bool {
        self.next(Syntax { newlines: true, backslash: false, comments: true, quakec: false })
    }
    /// whether the token is this one character
    #[inline(always)]
    pub fn is(&self, c: u8) -> bool {
        // SAFETY: the token always holds at least its terminator
        self.len == 1 && unsafe { *self.token } == c
    }
    #[inline(always)]
    pub fn token(&self) -> &[u8] {
        // SAFETY: next() wrote that many
        unsafe { core::slice::from_raw_parts(self.token, self.len) }
    }
    pub fn token_ptr(&self) -> *const c_char {
        self.token as *const c_char
    }
}
