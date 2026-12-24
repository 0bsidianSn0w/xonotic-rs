// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Rudolf Polzer (divVerent), Wolfgang Bumiller (Blub\0) and Ashley Rose Hale (LadyHavoc)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/ft2.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Font sizes: which loaded size a text gets, and setting the size of a FreeType face.
//! One glyph of a map: finding it in the font or its fallbacks, its pixels and its metrics.

use super::size::{set_size, snap};
use super::types::*;
use crate::sys::ft2_settings_t;
use core::ffi::{c_int, c_uint, c_ulong};

const NO_HINTING: i32 = 0x2;
const RENDER: i32 = 0x4;
const FORCE_AUTOHINT: i32 = 0x20;
const MONOCHROME: i32 = 0x1000;
const NO_AUTOHINT: i32 = 0x8000;
const TARGET_NORMAL: i32 = 0;
const TARGET_LIGHT: i32 = 1 << 16;
const TARGET_MONO: i32 = 2 << 16;

const MODE_MONO: c_int = 1;
const MODE_GRAY: c_int = 2;
const MODE_GRAY2: c_int = 3;
const MODE_GRAY4: c_int = 4;

/// FreeType's flags for r_font_antialias and r_font_hinting
pub fn load_flags(s: &ft2_settings_t) -> i32 {
    if s.antialias == 0 {
        (match s.hinting {
            0 => NO_HINTING | NO_AUTOHINT,
            1 | 2 => FORCE_AUTOHINT,
            _ => 0,
        }) | TARGET_MONO | MONOCHROME
    } else {
        match s.hinting {
            0 => NO_HINTING | NO_AUTOHINT | TARGET_NORMAL,
            1 => FORCE_AUTOHINT | TARGET_LIGHT,
            2 => FORCE_AUTOHINT | TARGET_NORMAL,
            _ => TARGET_NORMAL,
        }
    }
}

/// Renders the glyph of `ch` from `font`, or from the first fallback font that has it, or the font's "missing" glyph.
/// None if FreeType can't.
///
/// # Safety
/// `font` is loaded and set to `size`. The result is valid until the next glyph is loaded.
pub unsafe fn render(font: *mut Font, size: f32, ch: c_ulong, flags: i32) -> Option<*const GlyphSlot> {
    let load = |face: *mut Face, index: c_uint| (ft().load_glyph)(face, index, RENDER | flags) == 0;
    let face = (*font).face;
    let index = (ft().get_char_index)(face, ch);
    if index == 0 {
        let mut fallback = (*font).next;
        while !fallback.is_null() {
            if set_size(fallback, size, size) {
                let face = (*fallback).face;
                let index = (ft().get_char_index)(face, ch);
                if index != 0 && load(face, index) {
                    return Some((*face).glyph);
                }
            }
            fallback = (*fallback).next;
        }
    }
    load(face, index).then(|| (*face).glyph as *const GlyphSlot)
}

/// Copies a bitmap into the alpha of `image` (RGBA), the first pixel at byte `base`, at most `h` rows. False if the
/// kind of bitmap isn't known. What is outside the image is skipped; the C writes past the end there.
///
/// # Safety
/// `bmp` is a bitmap of FreeType's.
pub unsafe fn copy_bitmap(bmp: &Bitmap, image: &mut [u8], base: usize, pitch: usize, h: usize) -> bool {
    let width = bmp.width.max(0) as usize;
    let stride = bmp.pitch.unsigned_abs() as usize;
    let mode = bmp.pixel_mode as c_int;
    let used = match mode {
        MODE_MONO => width.div_ceil(8),
        MODE_GRAY2 => width.div_ceil(4),
        MODE_GRAY4 => width.div_ceil(2),
        // whole rows, whatever the width
        MODE_GRAY => bmp.pitch.max(0) as usize,
        _ => return false,
    };
    if used == 0 || bmp.buffer.is_null() {
        return true;
    }
    for y in 0..h {
        let src = core::slice::from_raw_parts(bmp.buffer.offset(y as isize * bmp.pitch as isize), used.min(stride));
        let Some(dst) = image.get_mut(base + y * pitch..) else { break };
        let alpha = dst.chunks_exact_mut(BYTES_PER_PIXEL).map(|p| &mut p[3]);
        match mode {
            // all pixels of a byte are written, also those right of the glyph
            MODE_MONO => alpha.zip(src.iter().flat_map(|&c| (0..8).map(move |i| if c << i & 0x80 != 0 { 255 } else { 0 }))).for_each(|(a, v)| *a = v),
            // the C's mask is 0xA0 instead of 0xC0, so only the upper bit of each pixel counts
            MODE_GRAY2 => alpha.zip(src.iter().flat_map(|&c| (0..4).map(move |i| ((c << (2 * i)) & 0xA0) >> 6))).for_each(|(a, v)| *a = v * 0x55),
            MODE_GRAY4 => alpha.zip(src.iter().flat_map(|&c| [c >> 4, c & 0xf])).for_each(|(a, v)| *a = v * 0x11),
            _ => alpha.zip(src).for_each(|(a, &v)| *a = v),
        }
    }
    true
}

/// The glyph's place in the texture and on the screen (in units of the font size). The cell is `column`, `row` of a map
/// of `chars` * `chars` cells.
pub fn metrics(glyph: &GlyphSlot, map: &Map, column: usize, row: usize, chars: usize, pad: super::postprocess::Padding) -> [f32; 10] {
    let cell = map.glyph_size;
    let size = map.size;
    let texture = cell.wrapping_mul(chars as c_int) as f64;
    let width = glyph.bitmap.width.wrapping_add((pad.l + pad.r) as c_int);
    let height = glyph.bitmap.rows.wrapping_add((pad.t + pad.b) as c_int);
    let from = |n: usize| (cell.wrapping_mul(n as c_int) as f64 / texture) as f32;
    let to = |min: f32, len: c_int| (min as f64 + len as f64 / texture) as f32;
    let (txmin, tymin) = (from(column), from(row));
    let vxmin = glyph.bitmap_left.wrapping_sub(pad.l as c_int) as f32 / size;
    let vymin = glyph.bitmap_top.wrapping_neg().wrapping_sub(pad.t as c_int) as f32 / size;
    let advance = glyph.advance.x as f64 / 64.0 / size as f64;
    [
        txmin,
        to(txmin, width),
        tymin,
        to(tymin, height),
        vxmin,
        vxmin + width as f32 / size,
        vymin,
        vymin + height as f32 / size,
        snap(advance as f32, 1.0 / size),
        0.0,
    ]
}
