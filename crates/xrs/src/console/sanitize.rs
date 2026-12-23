// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Blub\0, David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/console.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Text of the graphical font as plain ASCII without color codes (SanitizeString), for log files, console dumps and
//! comparing player names.

use super::hex3;
use core::ffi::c_char;

/// The translation table between the graphical font and plain ASCII (KB). Only character 0 gives 0.
pub static QFONT: [u8; 256] = {
    let special = *b"\0####.###\t\n# \r..[]0123456789.<=>";
    let special_high = *b"<=>##.#### # >..[]0123456789.<=>";
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 32 {
        t[i] = special[i];
        t[i + 128] = special_high[i];
        i += 1;
    }
    while i < 128 {
        t[i] = i as u8;
        t[i + 128] = i as u8;
        i += 1;
    }
    t[127] = b'<';
    t[255] = b'<';
    t
};

/// Writes `text` to `out` (which may be the same memory) and terminates it. A caret pair and a caret that starts no
/// color code give one caret.
///
/// # Safety
/// `text` is NUL-terminated, `out` holds as many bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_con_sanitize(text: *const c_char, out: *mut c_char) {
    let (mut p, mut o) = (text as *const u8, out as *mut u8);
    loop {
        let c = *p;
        if c == 0 {
            break;
        }
        if c == b'^' {
            let next = *p.add(1);
            if next.is_ascii_digit() {
                p = p.add(2);
                continue;
            }
            if next == b'x' && (*p.add(2)).is_ascii_hexdigit() && (*p.add(3)).is_ascii_hexdigit() && (*p.add(4)).is_ascii_hexdigit() {
                p = p.add(5);
                continue;
            }
            if next == b'^' {
                p = p.add(1);
            }
        }
        *o = QFONT[c as usize];
        p = p.add(1);
        o = o.add(1);
    }
    *o = 0;
}

/// length of the color code at the start of `s`, 0 if there is none
#[inline]
pub(super) fn color_code(s: &[u8]) -> usize {
    match s {
        [b'^', b'0'..=b'9', ..] => 2,
        [b'^', b'x', rest @ ..] if hex3(rest) => 5,
        _ => 0,
    }
}
