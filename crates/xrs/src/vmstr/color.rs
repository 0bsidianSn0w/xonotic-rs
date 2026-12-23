// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), VorteX, bones_was_here,
// David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/common.c (COM_StringDecolorize, COM_StringLengthNoColors) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Color codes: ^0 to ^9, ^xRGB with three hex digits, and ^^ for a caret. Everything else after a caret is two
//! ordinary characters; a caret at the very end is an unfinished code.

use super::{bytes, copy, find_either};
use core::ffi::c_char;

/// what follows a caret (`s` starts behind it)
enum Code {
    /// nothing: the text ends
    End,
    /// a color code, with this many characters behind the caret
    Color(usize),
    /// a second caret
    Caret,
    /// some other character
    Other(u8),
}

#[inline]
fn code(s: &[u8]) -> Code {
    match s.first() {
        None => Code::End,
        Some(b'x') if s.len() >= 4 && s[1..4].iter().all(u8::is_ascii_hexdigit) => Code::Color(4),
        Some(b'0'..=b'9') => Code::Color(1),
        Some(b'^') => Code::Caret,
        Some(&c) => Code::Other(c),
    }
}

/// the text: up to its terminator, and up to `size` bytes unless that is 0
#[inline]
unsafe fn text<'a>(s: *const c_char, size: usize) -> &'a [u8] {
    if size == 0 {
        return bytes(s);
    }
    let mut n = 0;
    while n < size && *s.add(n) != 0 {
        n += 1;
    }
    core::slice::from_raw_parts(s as *const u8, n)
}

fn length(s: &[u8]) -> (usize, bool) {
    let mut len = s.len();
    let mut i = 0;
    while let Some(n) = find_either(&s[i..], b'^', b'^') {
        i += n + 1;
        match code(&s[i..]) {
            Code::End => return (len, false),
            Code::Color(n) => {
                len -= 1 + n;
                i += n;
            }
            Code::Caret => {
                len -= 1;
                i += 1;
            }
            Code::Other(_) => i += 1,
        }
    }
    (len, true)
}

/// `COM_StringLengthNoColors`: bytes of `s` without its color codes; `valid` gets false if it ends in an unfinished
/// code.
///
/// # Safety
/// `s` is NUL-terminated or (`size` not 0) holds `size` bytes; `valid` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn xrs_com_stringlengthnocolors(s: *const c_char, size: usize, valid: *mut bool) -> usize {
    let (len, ok) = length(text(s, size));
    if !valid.is_null() {
        *valid = ok;
    }
    len
}

/// the output of COM_StringDecolorize: unlike Out it gives up when it is full
struct Cut {
    p: *mut u8,
    len: usize,
    /// characters that still fit in front of the terminator
    left: usize,
}
impl Cut {
    /// false: it did not fit; what did is terminated
    #[inline]
    fn put(&mut self, s: &[u8]) -> bool {
        let n = s.len().min(self.left);
        unsafe {
            copy(s, self.p.add(self.len), n);
            self.len += n;
            self.left -= n;
            if n < s.len() {
                *self.p.add(self.len) = 0;
            }
        }
        n == s.len()
    }
}

/// None: the output buffer was too small
fn decolorize(s: &[u8], out: &mut Cut, escape: bool) -> Option<()> {
    // when escaping, carets that stay are doubled (but not the one in front of an ordinary character)
    let caret: &[u8] = if escape { b"^^" } else { b"^" };
    let mut i = 0;
    loop {
        // text between codes is short as a rule: up to 16 characters are copied while looking for the next one
        let end = s.len().min(i + 16.min(out.left));
        while i < end && s[i] != b'^' {
            unsafe { *out.p.add(out.len) = s[i] };
            out.len += 1;
            out.left -= 1;
            i += 1;
        }
        let run = if s.get(i) == Some(&b'^') { Some(0) } else { find_either(&s[i..], b'^', b'^') };
        let n = run.unwrap_or(s.len() - i);
        if n > 0 && !out.put(&s[i..i + n]) {
            return None;
        }
        if run.is_none() {
            return Some(());
        }
        i += n + 1;
        let mut put = |s: &[u8]| if out.put(s) { Some(()) } else { None };
        match code(&s[i..]) {
            Code::End => {
                put(caret)?;
                return Some(());
            }
            Code::Color(n) => {
                i += n;
                continue;
            }
            Code::Caret => put(caret)?,
            Code::Other(b'x') => {
                put(caret)?;
                put(b"x")?;
            }
            Code::Other(c) => put(&[b'^', c])?,
        }
        i += 1;
    }
}

/// `COM_StringDecolorize`: copies `s` without its color codes and returns the length, or 0 if it did not fit
/// (what fitted is in `out`, terminated).
///
/// # Safety
/// `s` is NUL-terminated or (`size` not 0) holds `size` bytes; `out` holds `outsize` bytes and does not overlap `s`.
#[no_mangle]
pub unsafe extern "C" fn xrs_com_stringdecolorize(s: *const c_char, size: usize, out: *mut c_char, outsize: usize, escape_carets: bool) -> usize {
    if outsize < 1 {
        return 0;
    }
    let mut o = Cut { p: out as *mut u8, len: 0, left: outsize - 1 };
    if decolorize(text(s, size), &mut o, escape_carets).is_none() {
        return 0;
    }
    *o.p.add(o.len) = 0;
    o.len
}
