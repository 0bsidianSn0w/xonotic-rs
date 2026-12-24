// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_screen.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Messages in the middle of the screen, and how far loading is.

use super::{max, min};
use crate::msg::write::c_int_f64;
use crate::sys::dp_font_t;
use crate::v4::c_int as to_int;
use core::ffi::{c_char, c_int, CStr};

type Text = unsafe extern "C" fn(x: f32, y: f32, text: *const c_char, len: usize, w: f32, h: f32, r: f32, g: f32, b: f32, a: f32, flags: c_int, color: *mut c_int, ignorecodes: bool, font: *const dp_font_t) -> f32;
type Width = unsafe extern "C" fn(text: *const c_char, len: usize, w: f32, h: f32, ignorecodes: bool, font: *const dp_font_t) -> f32;

/// How many lines a message has.
///
/// # Safety
/// `text` ends with a 0.
#[no_mangle]
pub unsafe extern "C" fn xrs_screen_lines(text: *const c_char) -> c_int {
    1 + CStr::from_ptr(text).to_bytes().iter().filter(|&&c| c == b'\n').count() as c_int
}

/// The \n and \\ of the cprint command, in place.
///
/// # Safety
/// `text` writable, ends with a 0.
#[no_mangle]
pub unsafe extern "C" fn xrs_screen_unescape(text: *mut c_char) {
    let len = CStr::from_ptr(text).count_bytes();
    let text = core::slice::from_raw_parts_mut(text.cast::<u8>(), len + 1);
    let (mut from, mut to) = (0, 0);
    while from < len {
        let c = text[from];
        from += 1;
        if c == b'\\' {
            // (a single one at the end stays; the C also copies the 0 after it, and writes one more)
            match text[from] {
                b'n' => text[to] = b'\n',
                b'\\' => text[to] = b'\\',
                other => {
                    text[to] = b'\\';
                    to += 1;
                    if other == 0 {
                        break;
                    }
                    text[to] = other;
                }
            }
            from += 1;
        } else {
            text[to] = c;
        }
        to += 1;
    }
    text[to] = 0;
}

/// Draws the first `remaining` characters of a message, each line centered (the loop of SCR_DrawCenterString).
///
/// # Safety
/// `message` ends with a 0; the functions are DrawQ_String and DrawQ_TextWidth.
#[no_mangle]
pub unsafe extern "C" fn xrs_screen_center(message: *const c_char, lines: c_int, mut remaining: c_int, conwidth: c_int, conheight: c_int, text: Text, width: Width, font: *const dp_font_t) {
    let mut y = if lines <= 4 { c_int_f64(conheight as f64 * 0.35) } else { 48 };
    let mut color = -1;
    for line in CStr::from_ptr(message).to_bytes().split(|&c| c == b'\n') {
        let start = line.as_ptr().cast();
        // (for an empty line too: a length of 0 is the whole rest of the text, whose width isn't used)
        let w = width(start, line.len(), 8.0, 8.0, false, font);
        if !line.is_empty() {
            let shown = remaining.min(line.len() as c_int);
            text((to_int(conwidth as f32 - w) / 2) as f32, y as f32, start, shown as usize, 8.0, 8.0, 1.0, 1.0, 1.0, 1.0, 0, &mut color, false, font);
            remaining -= shown;
            if remaining <= 0 {
                return;
            }
        }
        y += 8;
    }
}

/// the last three members of `loadingscreenstack_t`: what part of all the loading something is, and how much of it is
/// done
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Part {
    from: f32,
    len: f32,
    done: f32,
}

/// The next part of `parent` (or everything, if it is null), `len` of it long but no longer than what is left.
///
/// # Safety
/// `parent` valid or null, `part` writable.
#[no_mangle]
pub unsafe extern "C" fn xrs_loading_push(parent: *const Part, len: f32, part: *mut Part) {
    *part = match parent.as_ref() {
        None => Part { from: 0.0, len: 1.0, done: 0.0 },
        Some(p) => {
            let from = p.from + p.len * p.done;
            let (len, left) = (p.len * len, p.from + p.len - from);
            Part { from, len: if len > left { left } else { len }, done: 0.0 }
        }
    };
}

/// `part` of `parent` is done.
///
/// # Safety
/// Both valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_loading_pop(parent: *mut Part, part: *const Part) {
    let (p, part) = (&mut *parent, &*part);
    p.done = (part.from + part.len - p.from) / p.len;
}

/// Where the loading picture goes (from SCR_DrawLoadingScreen): its corners from its size, the console's size and how
/// many of its units a pixel is (1 without scr_loadingscreen_scale_base).
///
/// # Safety
/// `verts` writable.
#[no_mangle]
pub unsafe extern "C" fn xrs_loading_picture(verts: *mut [[f32; 3]; 4], width: f32, height: f32, scale: f32, unit_x: f32, unit_y: f32, limit: c_int, conwidth: c_int, conheight: c_int) {
    let (conwidth, conheight) = (conwidth as f32, conheight as f32);
    let (mut w, mut h) = (width * scale * unit_x, height * scale * unit_y);
    let (sw, sh) = (w / conwidth, h / conheight);
    let over = match limit {
        1 => max(sw, sh),
        2 => min(sw, sh),
        3 => sw,
        4 => sh,
        _ => 1.0,
    };
    if over > 1.0 {
        w /= over;
        h /= over;
    }
    let (x, y) = ((conwidth - w) / 2.0, (conheight - h) / 2.0);
    *verts = [[x, y, 0.0], [x + w, y, 0.0], [x + w, y + h, 0.0], [x, y + h, 0.0]];
}
