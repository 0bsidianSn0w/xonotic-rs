// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), David Knapp (Cloudwalk)
// and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_draw.c (LoadFont, LoadFont_f) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! 2D drawing: pictures by name, the shapes made of them, font settings, and the classic HUD (engine/gl_draw.c and
//! What a font is made of: the widths file next to an old-style font, and the arguments of the loadfont command.

use super::pics::{env, MAX_QPATH};
use crate::msg::token::xrs_com_parsetoken_simple;
use crate::sys::dp_font_t;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int, c_uint};

const MAX_FONT_SIZES: usize = 16;

extern "C" {
    fn atof(s: *const c_char) -> f64;
    fn atoi(s: *const c_char) -> c_int;
}

/// Reads a .width file: 256 widths, and between them "extraspacing x" (added to the widths after it) and "scale x".
/// Returns false if it ends early, which makes LoadFont give up where it is.
///
/// # Safety
/// `text` is NUL-terminated; `token` and `token_len` are com_token and com_token_len; the rest are fields of a font.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_fontwidths(text: *const c_char, token: *mut c_char, token_len: *mut c_uint, widths: &mut [f32; 256], scale: &mut f32) -> bool {
    let mut p = text;
    let mut next = || xrs_com_parsetoken_simple(&mut p, false, false, true, token, token_len);
    let mut extraspacing = 0.0f32;
    let mut ch = 0;
    while ch < 256 {
        if !next() {
            return false;
        }
        match *token as u8 {
            b'0'..=b'9' | b'+' | b'-' | b'.' => {
                widths[ch] = (atof(token) + extraspacing as f64) as f32;
                ch += 1;
            }
            _ => {
                let target = match bytes(token) {
                    b"extraspacing" => Some(&mut extraspacing),
                    b"scale" => Some(&mut *scale),
                    _ => {
                        (env().con_dprintf)(c"Warning: skipped unknown font property %s\n".as_ptr(), token);
                        None
                    }
                };
                if !next() {
                    return false;
                }
                if let Some(v) = target {
                    *v = atof(token) as f32;
                }
            }
        }
    }
    true
}

/// one "name:face" of a comma separated list
///
/// Copies the name of the first entry of `list` and returns its face (0 if it has none).
unsafe fn entry(list: *const c_char, name: &mut [c_char; MAX_QPATH]) -> c_int {
    let s = bytes(list);
    let comma = s.iter().position(|&c| c == b',');
    let colon = s[..comma.unwrap_or(s.len())].iter().position(|&c| c == b':');
    let face = colon.map_or(0, |i| atoi(list.add(i + 1)));
    match colon.or(comma) {
        Some(len) if len < MAX_QPATH => {
            core::ptr::copy_nonoverlapping(list, name.as_mut_ptr(), len);
            name[len] = 0;
        }
        // the last one, or too long: this also cuts it off
        _ => {
            (env().strlcpy)(name.as_mut_ptr(), list, MAX_QPATH, c"LoadFont_f".as_ptr(), 0);
        }
    }
    face
}

/// The arguments of "loadfont name file[:face][,fallback[:face]...] [scale x] [voffset x] [sizes...]" after the name:
/// sets the font's faces, fallbacks and sizes, and returns the main file, scale and offset.
///
/// # Safety
/// `files` and the `argc` strings of `argv` are NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_loadfont_args(
    font: *mut dp_font_t, files: *const c_char, argc: c_int, argv: *const *const c_char, mainfont: &mut [c_char; MAX_QPATH], scale: &mut f32,
    voffset: &mut f32,
) {
    let f = &mut *font;
    f.fallbacks = [[0; MAX_QPATH]; 3];
    f.fallback_faces = [0; 3];
    f.req_face = entry(files, mainfont);
    let mut rest = files;
    for (name, face) in f.fallbacks.iter_mut().zip(&mut f.fallback_faces) {
        let Some(comma) = bytes(rest).iter().position(|&c| c == b',') else { break };
        rest = rest.add(comma + 1);
        if *rest == 0 {
            break;
        }
        *face = entry(rest, name);
    }

    // size 0 is the default size, -1 an unused slot
    f.req_sizes = [-1.0; MAX_FONT_SIZES];
    f.req_sizes[0] = 0.0;
    *scale = 1.0;
    *voffset = 0.0;
    let argv = if argc > 0 { core::slice::from_raw_parts(argv, argc as usize) } else { &[] };
    let mut args = argv.iter().skip(3);
    let mut sizes = 0;
    let mut full = false;
    while let Some(&arg) = args.next() {
        match bytes(arg) {
            b"scale" => {
                if let Some(&v) = args.next() {
                    *scale = atof(v) as f32;
                }
            }
            b"voffset" => {
                if let Some(&v) = args.next() {
                    *voffset = atof(v) as f32;
                }
            }
            _ if full => {}
            _ => {
                let size = atof(arg) as f32;
                // no crap sizes, and none twice
                if !(size > 0.001 && size < 1000.0) || f.req_sizes[..sizes].contains(&size) {
                    continue;
                }
                if sizes == MAX_FONT_SIZES {
                    (env().con_printf)(c"^3Warning: specified more than %i different font sizes, exceding ones are ignored\n".as_ptr(), MAX_FONT_SIZES as c_int);
                    full = true;
                    continue;
                }
                f.req_sizes[sizes] = size;
                sizes += 1;
            }
        }
    }
}
