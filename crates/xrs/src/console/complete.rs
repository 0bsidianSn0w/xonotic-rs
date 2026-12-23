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

//! The last part of Con_CompleteCommandLine: putting what all matches have in common into the line.

use super::nicks;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int};

/// Completes the word at `pos`, of which `typed` characters are there, in `line` (of `size` bytes), and returns the end
/// of the completed text, where it terminates the line.
///
/// `text` is a match and `lists` are the lists of commands, cvars and aliases that match (null if none; they end with a
/// null). With `nick` player names match too and the text comes from the first of them. A `single` match gets a space
/// behind it, a single name also its colors.
///
/// # Safety
/// `line` holds `size` bytes and contains the word; `text` and the lists' strings are NUL-terminated and not in `line`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_con_complete(line: *mut c_char, size: c_int, pos: c_int, typed: c_int, text: *const c_char, lists: *const *const *const c_char, single: bool, nick: bool, flags: c_int) -> c_int {
    let line = core::slice::from_raw_parts_mut(line as *mut u8, size as usize);
    let start = pos as usize;
    let text = if nick { nicks::completion() } else { bytes(text) };
    // strings end with the terminator here (the C reads on behind it if a match is shorter than what was typed)
    let at = |s: &[u8], i: usize| s.get(i).copied().unwrap_or(0);

    // as far as commands, cvars and aliases agree with the text; names were cut to that before
    let mut len = typed as usize;
    while at(text, len) != 0 {
        len += 1;
    }
    for k in 0..3 {
        let mut l = *lists.add(k);
        while !l.is_null() && !(*l).is_null() {
            let other = bytes(*l);
            len = (typed as usize..len).find(|&i| at(other, i) != text[i]).unwrap_or(len);
            l = l.add(1);
        }
    }
    len = len.min(line.len().saturating_sub(1 + start)).min(text.len());
    line[start..start + len].copy_from_slice(&text[..len]);
    let mut end = start + len;
    if single && end + 1 < line.len() {
        if nick {
            let (offset, name, matchpos) = nicks::first();
            end = (pos - offset).max(0) as usize;
            // (the C copies a negative number of bytes for a word in the last three bytes of the line)
            let len = name.len().min(line.len().saturating_sub(3 + start));
            line[end..end + len].copy_from_slice(&name[..len]);
            end += len;
            if end + 7 < line.len() {
                // there is room for a color code, a space and the terminator
                end = nicks::add_last_color(line, end, matchpos, flags);
            }
        }
        line[end] = b' ';
        end += 1;
    }
    line[end] = 0;
    end as c_int
}
