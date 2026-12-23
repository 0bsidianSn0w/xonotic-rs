// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002 Mathieu Olivier
// Copyright (C) 2003-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/com_infostring.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Reading "\key\value\key\value" (InfoString_GetValue) out of a packet. The engine's other uses keep the C.
//!
//! The C steps over at least one character for every key and value, so a string that ends in the middle of a pair makes
//! it step over the terminator and go on behind it. Inside the packet that is kept: a server that sends such a
//! string gets the same (odd) entry. Behind the end of the packet, where the C reads old stack memory, there are only
//! zeros here.

/// The value of `key`, at most `max` bytes; empty if there is none. `key` is not empty and has no \ in it.
pub fn value<'a>(s: &'a [u8], key: &[u8], max: usize) -> &'a [u8] {
    let at = |i: usize| s.get(i).copied().unwrap_or(0);
    let end = |mut i: usize| {
        while !matches!(at(i), 0 | b'\\') {
            i += 1;
        }
        i
    };
    let mut pos = 0;
    while at(pos) == b'\\' {
        let behind = pos + 1 + key.len();
        if s.get(pos + 1..behind) == Some(key) && matches!(at(behind), 0 | b'\\') {
            let start = if at(behind) == b'\\' { behind + 1 } else { behind };
            return s.get(start..end(start).min(start + max)).unwrap_or(&[]);
        }
        pos = end(pos + 2); // the key
        if at(pos) == b'\\' {
            pos += 1;
        }
        pos = end(pos + 1); // the value
    }
    &[]
}
