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

//! Con_DrawInput: the console's or the chat's input line. It scrolls to the left when it is longer than the screen, shows
//! the color code the cursor is in as text, and has a blinking cursor.

use super::draw::xrs_con_drawstring;
use super::hex3;
use super::print::LINE;
use crate::msg::write::c_int_f64;
use crate::sys::dp_font_t;
use crate::text::xrs_draw_textwidth;
use crate::utf8::{enabled, u8_encodech};
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int};
use core::mem::MaybeUninit;
use core::ptr::{copy_nonoverlapping, null_mut};

/// the C's buffer: MAX_INPUTLINE, the longest code shown (^xRGB), "say_team:", the terminator
const SIZE: usize = LINE + 5 + 9 + 1;

/// Where the color code the cursor is inside of starts, and its length: the code is then shown as text in front of its
/// effect
fn code_at_cursor(text: &[u8], cursor: usize) -> Option<(usize, usize)> {
    if cursor >= text.len() {
        return None;
    }
    let i = (1..5).take_while(|i| *i < cursor).find(|i| text[cursor - i] == b'^')?;
    let caret = cursor - i;
    let next = text[caret + 1];
    let len = if i == 1 && next == b'^' {
        1
    } else if i == 1 && next.is_ascii_digit() {
        2
    } else if next == b'x' && hex3(&text[caret + 2..]) {
        5
    } else {
        return None;
    };
    // an even number of carets shows carets and starts no code
    let carets = 1 + text[1..caret].iter().rev().take_while(|c| **c == b'^').count();
    (text.len() + len + 1 < SIZE && carets & 1 != 0).then_some((caret, len))
}

/// Draws the line `text` at `x`, `y` with `prefix` in front (null for the console, whose prompt is part of the line).
/// `cursor`: 0 not visible now, 1 overwriting, 2 inserting
///
/// # Safety
/// The strings are NUL-terminated, `text` with less than MAX_INPUTLINE characters, `font` is valid.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_con_drawinput(text: *const c_char, cursorpos: c_int, prefix: *const c_char, font: *const dp_font_t, mut x: f32, y: f32, size: f32, conwidth: f32, cursor: c_int) {
    let line = bytes(text);
    let mut len = line.len();
    // a cursor outside of the text: the C reads there what is left on the stack
    let cursorpos = cursorpos.max(0) as usize;
    let mut changed = MaybeUninit::<[u8; SIZE]>::uninit();
    let mut text = text;
    if let Some((caret, n)) = code_at_cursor(line, cursorpos) {
        // str^2ing is drawn as str^2^^2ing, str^^ing as str^^^^ing
        let to = changed.as_mut_ptr() as *mut u8;
        let mid = caret + n;
        copy_nonoverlapping(line.as_ptr(), to, mid);
        *to.add(mid) = b'^';
        copy_nonoverlapping(line.as_ptr().add(caret), to.add(mid + 1), len - caret);
        len += n + 1;
        *to.add(len) = 0;
        text = to as *const c_char;
    }

    let width = |s: *const c_char, len: &mut usize, color: *mut c_int| xrs_draw_textwidth(s, len, size, size, 1.0, 1.0, color, false, font, 1000000000.0);
    let mut prefix_start = 0;
    if !prefix.is_null() {
        prefix_start = c_int_f64(x as f64);
        x += width(prefix, &mut 0, null_mut());
    }
    let mut color: c_int = -1;
    let mut before = 0.0;
    if cursorpos > 0 {
        before = width(text, &mut { cursorpos }, &mut color);
    }

    let mut start = c_int_f64(x as f64 + (conwidth - x) as f64 * 0.95 - before as f64); // scroll
    if start as f32 >= x {
        start = c_int_f64(x as f64);
    } else if !prefix.is_null() {
        prefix_start = c_int_f64((prefix_start as f32 - (x - start as f32)) as f64);
    }
    if !prefix.is_null() {
        xrs_con_drawstring(prefix_start as f32, y, prefix, 0, size, null_mut(), font);
    }
    xrs_con_drawstring(start as f32, y, text, len + 3, size, null_mut(), font);

    if cursor != 0 {
        // solid or a triangle facing right
        let ch = 11 + 130 * (cursor - 1) as u32;
        let mut s = [0 as c_char; 16];
        if enabled() {
            u8_encodech(0xe000 + ch, null_mut(), s.as_mut_ptr());
        } else {
            s[0] = ch as c_char;
        }
        xrs_con_drawstring(start as f32 + before, y, s.as_ptr(), 0, size, &mut color, font);
    }
}
