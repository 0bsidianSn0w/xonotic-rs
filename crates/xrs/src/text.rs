// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_draw.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Text layout: the width of a string in a font, how much of it fits in a width, and the color it ends in
//! (replaces DrawQ_TextWidth_UntilWidth_TrackColors_Scale in engine/gl_draw.c, behind every text width the
//! HUD, menu, console and CSQC ask for). Exact: the same float sums in the same order, the same calls into the
//! FreeType side (ft2.c) with the same arguments, and the C's quirks (the length it reports after an
//! unrecognized color code, U+E000 not mapped to 0).

use crate::sys::{dp_font_t, ft2_font_s};
use crate::utf8::getnchar_macro;
use core::ffi::{c_char, c_int, c_void};
use core::ptr::null_mut;

/// glyph_slot_t of engine/ft2_fontdefs.h (gl_draw.c checks the layout)
#[repr(C)]
pub struct Glyph {
    pub image: bool,
    pub coords: [f32; 8],
    pub advance_x: f32,
    pub advance_y: f32,
}

/// the start of struct ft2_font_map_s of engine/ft2_fontdefs.h, up to the glyphs (gl_draw.c checks it)
#[repr(C)]
pub struct FontMap {
    pub start: u32,
    pub size: f32,
    pub int_size: f32,
    pub glyph_size: c_int,
    pub next: *mut FontMap,
    pub pic: *mut c_void,
    pub static_tex: bool,
    pub glyphs: [Glyph; 256],
}

const _: () = assert!(core::mem::size_of::<Glyph>() == 44 && core::mem::offset_of!(Glyph, advance_x) == 36);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::offset_of!(FontMap, glyphs) == 36);

/// ft2_oldstyle_map: the marker for "the last character came from the old-style width table"
const OLDSTYLE: *mut FontMap = usize::MAX as *mut FontMap;
const STRING_COLOR_DEFAULT: c_int = 7;

extern "C" {
    fn Font_IndexForSize(font: *mut ft2_font_s, size: f32, outw: *mut f32, outh: *mut f32) -> c_int;
    fn Font_MapForIndex(font: *mut ft2_font_s, index: c_int) -> *mut FontMap;
    fn Font_GetMapForChar(font: *mut ft2_font_s, map_index: c_int, ch: u32, outmap: *mut *mut FontMap, outmapch: *mut c_int) -> bool;
    fn Font_GetKerningForMap(font: *mut ft2_font_s, map_index: c_int, w: f32, h: f32, left: u32, right: u32, outx: *mut f32, outy: *mut f32) -> bool;
}

/// RGBstring_to_colorindex: the three hex digits after ^x, as the color index 0x1RGBf, or 0 if one isn't hex
#[inline]
unsafe fn rgb_colorindex(mut s: *const u8) -> c_int {
    let mut ind: c_int = 1 << 4;
    loop {
        let c = *s;
        if c.is_ascii_digit() {
            ind |= (c - b'0') as c_int;
        } else {
            let l = c.to_ascii_lowercase();
            if (b'a'..=b'f').contains(&l) {
                ind |= l as c_int - 87;
            } else {
                return 0;
            }
        }
        s = s.add(1);
        ind <<= 4;
        if ind & 0x10000 != 0 {
            return ind | 0xf;
        }
    }
}

/// DrawQ_TextWidth_UntilWidth_TrackColors_Scale. Always counts at least one character if `maxwidth` <= 0.
///
/// # Safety
/// `text` NUL-terminated or `*maxlen` bytes long, `maxlen` and `fnt` valid, `outcolor` null or valid.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_draw_textwidth(text: *const c_char, maxlen: *mut usize, mut w: f32, mut h: f32, sw: f32, _sh: f32, outcolor: *mut c_int, ignorecolorcodes: bool, fnt: *const dp_font_t, mut maxwidth: f32) -> f32 {
    let start = text;
    let mut text = text;
    let mut x = 0.0f32;
    let mut prevch: u32 = 0;
    let mut kx = 0.0f32;
    let mut map_index: c_int = 0;
    let mut mapch: c_int = 0;
    let mut fontmap: *mut FontMap = null_mut();
    let mut map: *mut FontMap = null_mut();
    let ft2 = (*fnt).ft2;
    let mut snap = true;
    let mut least_one = false;

    if h == 0.0 {
        h = w;
    }
    if h == 0.0 {
        w = 1.0;
        h = 1.0;
        snap = false;
    }
    w *= (*fnt).settings.scale;
    h *= (*fnt).settings.scale;

    // the most fitting size
    if !ft2.is_null() {
        map_index = if snap { Font_IndexForSize(ft2, h, &mut w, &mut h) } else { Font_IndexForSize(ft2, h, null_mut(), null_mut()) };
        fontmap = Font_MapForIndex(ft2, map_index);
    }
    let dw = w * sw;
    if *maxlen < 1 {
        *maxlen = 1 << 30;
    }
    let mut colorindex = if outcolor.is_null() || *outcolor == -1 { STRING_COLOR_DEFAULT } else { *outcolor };
    if maxwidth <= 0.0 {
        least_one = true;
        maxwidth = -maxwidth;
    }
    // fontmap is only set for a map index in 0..MAX_FONT_SIZES
    let width_of: *const f32 = if fontmap.is_null() { (*fnt).width_of.as_ptr() } else { (*fnt).width_of_ft2.as_ptr().add(map_index as usize) as *const f32 };

    let mut i: usize = 0;
    loop {
        let bytes_left = (*maxlen).wrapping_sub(text.offset_from(start) as usize);
        if bytes_left == 0 || *text == 0 {
            break;
        }
        let i0 = i;
        let nextch = getnchar_macro(text, &mut text, bytes_left);
        let mut ch = nextch;
        i = text.offset_from(start) as usize;
        if ch == 0 {
            break;
        }
        if ch == b' ' as u32 && fontmap.is_null() {
            let sp = *width_of.add(b' ' as usize);
            // never skip the first character
            if (!least_one || i0 != 0) && x + sp * dw > maxwidth {
                i = i0;
                break; // can't draw this
            }
            x += sp * dw;
            continue;
        }
        if ch == b'^' as u32 && !ignorecolorcodes && i < *maxlen {
            // color codes are ASCII
            let c = *(text as *const u8);
            if c.is_ascii_digit() {
                colorindex = (c - b'0') as c_int;
                text = text.add(1);
                i += 1;
                continue;
            } else if c == b'x' && i.wrapping_add(3) < *maxlen {
                let t = rgb_colorindex((text as *const u8).add(1));
                if t != 0 {
                    colorindex = t;
                    i += 4;
                    text = text.add(4);
                    continue;
                }
            } else if c == b'^' {
                i += 1;
                text = text.add(1);
            }
            i = i.wrapping_sub(1);
        }
        ch = nextch;

        if fontmap.is_null() || (ch <= 0xff && (*fontmap).glyphs[ch as usize].image) || (0xe000..=0xe0ff).contains(&ch) {
            if ch > 0xe000 {
                ch -= 0xe000;
            }
            if ch > 0xff {
                continue;
            }
            if !fontmap.is_null() {
                map = OLDSTYLE;
            }
            prevch = 0;
            let cw = *width_of.add(ch as usize);
            if (!least_one || i0 != 0) && x + cw * dw > maxwidth {
                i = i0;
                break;
            }
            x += cw * dw;
        } else {
            if map.is_null() || map == OLDSTYLE || ch != prevch {
                Font_GetMapForChar(ft2, map_index, ch, &mut map, &mut mapch);
                if map.is_null() {
                    break;
                }
            }
            if prevch != 0 && Font_GetKerningForMap(ft2, map_index, w, h, prevch, ch, &mut kx, null_mut()) {
                x += kx * dw;
            }
            x += (*((*map).glyphs.as_ptr().add(mapch as u32 as usize))).advance_x * dw;
            prevch = ch;
        }
    }

    *maxlen = i;
    if !outcolor.is_null() {
        *outcolor = colorindex;
    }
    x
}
