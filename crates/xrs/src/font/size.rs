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

use super::types::*;
use crate::v4::c_int as to_int;
use core::ffi::{c_int, c_long};

/// Font_VirtualToRealSize: a size in console units in pixels, rounded
///
/// # Safety
/// The engine's video state is set up.
#[cfg_attr(not(feature = "difftest"), export_name = "Font_VirtualToRealSize")]
#[cfg_attr(feature = "difftest", export_name = "xrs_Font_VirtualToRealSize")]
pub unsafe extern "C" fn virtual_to_real_size(sz: f32) -> f32 {
    if sz < 0.0 {
        return sz;
    }
    let e = env();
    let vh = if *e.vid_height > 0 { *e.vid_height } else { to_int(*e.cvar_height) };
    let sn = sz * vh as f32 / *e.conheight;
    let mut si = to_int(sn);
    if sn - si as f32 >= 0.5 {
        si = si.wrapping_add(1);
    }
    si as f32
}

/// Font_SnapTo: `val` rounded to a multiple of `snapwidth`
#[inline]
pub fn snap(val: f32, snapwidth: f32) -> f32 {
    (((val / snapwidth + 0.5) as f64).floor() * snapwidth as f64) as f32
}

/// Font_SnapTo for the C
#[cfg_attr(not(feature = "difftest"), export_name = "Font_SnapTo")]
#[cfg_attr(feature = "difftest", export_name = "xrs_Font_SnapTo")]
pub extern "C" fn snap_to(val: f32, snapwidth: f32) -> f32 {
    snap(val, snapwidth)
}

/// Font_IndexForSize: the loaded size closest to a text size, or -1 if none is loaded. Sets `*outw` and `*outh` (if not
/// null) to it if it is close enough, which keeps the text sharp.
///
/// # Safety
/// `font` is loaded; `outw` and `outh` are null or valid.
#[cfg_attr(not(feature = "difftest"), export_name = "Font_IndexForSize")]
#[cfg_attr(feature = "difftest", export_name = "xrs_Font_IndexForSize")]
pub unsafe extern "C" fn index_for_size(font: *const Font, size: f32, outw: *mut f32, outh: *mut f32) -> c_int {
    let e = env();
    let (width, height) = (*e.vid_width as f32, *e.vid_height as f32);
    let (conwidth, conheight) = (*e.conwidth, *e.conheight);

    let mut x = size * height / conheight;
    let mut y = x;
    if !outw.is_null() && *outw != 0.0 {
        x = *outw * width / conwidth;
    }
    if !outh.is_null() && *outh != 0.0 {
        y = *outh * height / conheight;
    }
    if x < 0.0 {
        if y < 0.0 {
            x = 16.0;
            y = 16.0;
        } else {
            x = y;
        }
    } else if y < 0.0 {
        y = x;
    }

    let mut best = -1;
    let mut value = 1000000.0f32;
    let mut best_size = 0.0f32;
    let mut matchsize = -10000;
    for (m, &map) in (*font).font_maps.iter().enumerate() {
        if map.is_null() {
            continue;
        }
        let s = (*map).size;
        let v = (0.5 * (((s - x) as f64).abs() + ((s - y) as f64).abs())) as f32;
        // the bigger size if two match equally well
        if best == -1 || v < value || (v == value && (matchsize as f32) < s) {
            value = v;
            best = m as c_int;
            best_size = s;
            matchsize = to_int(s);
            if v == 0.0 {
                break;
            }
        }
    }
    // the C reads before the table if no size is loaded and any distance is close enough
    if best >= 0 && value <= *e.size_snapping {
        if !outh.is_null() {
            *outh = best_size * conheight / height;
        }
        if !outw.is_null() {
            *outw = best_size * conwidth / width;
        }
    }
    best
}

/// The face whose size `font` stands for: its own, or that of its first fallback if it is a picture itself.
///
/// # Safety
/// `font` is valid.
pub unsafe fn sized_face(font: *const Font) -> *mut Face {
    if !(*font).image_font {
        (*font).face
    } else if !(*font).next.is_null() {
        (*(*font).next).face
    } else {
        core::ptr::null_mut()
    }
}

/// Font_SetSize: makes FreeType render at this size (whole pixels only)
///
/// # Safety
/// `font` is valid.
pub unsafe fn set_size(font: *mut Font, w: f32, h: f32) -> bool {
    let f = &mut *font;
    // w == h is meant when w isn't set
    if f.currenth == h && ((w == 0.0 && (f.currentw == 0.0 || f.currentw == f.currenth)) || f.currentw == w) {
        return true;
    }
    let (w, h) = (to_int(w) as f32, to_int(h) as f32);
    if (ft().set_char_size)(sized_face(font), (w * 64.0) as c_long, (h * 64.0) as c_long, 72, 72) != 0 {
        return false;
    }
    f.currentw = w;
    f.currenth = h;
    true
}

/// Font_SearchSize: the biggest FreeType size at which the font's lines are at most `size` pixels high, or -1
///
/// # Safety
/// `font` is valid.
pub unsafe fn search_size(font: *mut Font, size: f32) -> f32 {
    let mut int_size = size;
    loop {
        let face = sized_face(font);
        // the C crashes without a face if the wanted size is the one set last
        if !set_size(font, int_size, int_size) || face.is_null() || (*face).size.is_null() {
            (env().con_printf)(c"^1ERROR: can't set size for font %s: %f ((%f))\n".as_ptr(), (*font).name.as_ptr(), size as f64, int_size as f64);
            return -1.0;
        }
        if ((*(*face).size).height >> 6) as f32 <= size {
            return int_size;
        }
        if int_size < 2.0 {
            (env().con_printf)(c"^1ERROR: no appropriate size found for font %s: %f\n".as_ptr(), (*font).name.as_ptr(), size as f64);
            return -1.0;
        }
        int_size -= 1.0;
    }
}
