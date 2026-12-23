// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), David Knapp (Cloudwalk)
// and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_draw.c (DrawQ_Pic and its relatives) of DarkPlaces; the original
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
//! The rectangles drawn by the HUD, menu, console and QuakeC. Coordinates are those of the 2D view; colors go
//! straight into the vertices.

use super::mesh::{pic_surface, quad, surface, texture, Corner};
use super::pics::{env, xrs_draw2d_cachepic, Pic, MAX_QPATH};
use crate::sys::model_t;
use core::ffi::{c_char, c_int};
use core::ptr::addr_of_mut;

extern "C" {
    // the C library's, as the C uses
    fn sin(x: f64) -> f64;
    fn cos(x: f64) -> f64;
}

/// the picture itself, or the white one for null, loaded and marked as used (Draw_GetPicTexture)
#[inline(always)]
unsafe fn ready(mut pic: *mut Pic) -> *mut Pic {
    if pic.is_null() {
        pic = xrs_draw2d_cachepic(c"white".as_ptr(), 0);
    }
    if (*pic).autoload != 0 && !(*pic).loaded() {
        (env().autoload)(pic);
    }
    (*pic).lastusedframe = *env().frame;
    pic
}

/// size 0 is the picture's own
#[inline(always)]
unsafe fn size(pic: *const Pic, width: f32, height: f32) -> (f32, f32) {
    (if width == 0.0 { (*pic).width as f32 } else { width }, if height == 0.0 { (*pic).height as f32 } else { height })
}

#[inline(always)]
unsafe fn draw(m: *mut model_t, pic: *mut Pic, drawflags: c_int, corners: [Corner; 4]) {
    let surf = pic_surface(m, pic, drawflags, (*pic).texflags);
    quad(m, surf, 0.0, corners);
}

/// DrawQ_Pic
///
/// # Safety
/// `m` is the UI mesh, `pic` null or one of the C's pictures. Main thread only, as everything here.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_draw2d_pic(m: *mut model_t, x: f32, y: f32, pic: *mut Pic, width: f32, height: f32, r: f32, g: f32, b: f32, a: f32, flags: c_int) {
    let pic = ready(pic);
    let (width, height) = size(pic, width, height);
    let color = &[r, g, b, a];
    draw(m, pic, flags, [
        Corner { x, y, s: 0.0, t: 0.0, color },
        Corner { x: x + width, y, s: 1.0, t: 0.0, color },
        Corner { x: x + width, y: y + height, s: 1.0, t: 1.0, color },
        Corner { x, y: y + height, s: 0.0, t: 1.0, color },
    ]);
}

/// DrawQ_Fill
///
/// # Safety
/// `m` is the UI mesh.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_draw2d_fill(m: *mut model_t, x: f32, y: f32, width: f32, height: f32, r: f32, g: f32, b: f32, a: f32, flags: c_int) {
    xrs_draw2d_pic(m, x, y, xrs_draw2d_cachepic(c"white".as_ptr(), 0), width, height, r, g, b, a, flags);
}

/// DrawQ_RotPic: turned by `angle` degrees around the point (`org_x`, `org_y`) of the picture, which is at (x, y)
///
/// # Safety
/// As `xrs_draw2d_pic`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_draw2d_rotpic(
    m: *mut model_t, x: f32, y: f32, pic: *mut Pic, width: f32, height: f32, org_x: f32, org_y: f32, angle: f32, r: f32, g: f32, b: f32, a: f32,
    flags: c_int,
) {
    const DEG2RAD: f32 = core::f64::consts::PI as f32 / 180.0;
    // the picture's axes; sines in double, then rounded
    let forward = -angle * DEG2RAD;
    let right = (-angle + 90.0) * DEG2RAD;
    let (sinf, cosf) = (sin(forward as f64) as f32, cos(forward as f64) as f32);
    let (sinr, cosr) = (sin(right as f64) as f32, cos(right as f64) as f32);
    let pic = ready(pic);
    let (width, height) = size(pic, width, height);
    let color = &[r, g, b, a];
    let (w, h) = (width - org_x, height - org_y);
    draw(m, pic, flags, [
        Corner { x: x - cosf * org_x - cosr * org_y, y: y - sinf * org_x - sinr * org_y, s: 0.0, t: 0.0, color },
        Corner { x: x + cosf * w - cosr * org_y, y: y + sinf * w - sinr * org_y, s: 1.0, t: 0.0, color },
        Corner { x: x + cosf * w + cosr * h, y: y + sinf * w + sinr * h, s: 1.0, t: 1.0, color },
        Corner { x: x - cosf * org_x + cosr * h, y: y - sinf * org_x + sinr * h, s: 0.0, t: 1.0, color },
    ]);
}

/// a corner of DrawQ_SuperPic, in the order of its arguments
#[repr(C)]
pub struct SuperCorner {
    pub s: f32,
    pub t: f32,
    pub color: [f32; 4],
}

/// DrawQ_SuperPic: `corners` are top left, top right, bottom left, bottom right
///
/// # Safety
/// As `xrs_draw2d_pic`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_draw2d_superpic(m: *mut model_t, x: f32, y: f32, pic: *mut Pic, width: f32, height: f32, corners: &[SuperCorner; 4], flags: c_int) {
    let pic = ready(pic);
    let (width, height) = size(pic, width, height);
    let at = |x: f32, y: f32, i: usize| Corner { x, y, s: corners[i].s, t: corners[i].t, color: &corners[i].color };
    draw(m, pic, flags, [at(x, y, 0), at(x + width, y, 1), at(x + width, y + height, 3), at(x, y + height, 2)]);
}

/// DrawQ_Line. `half_x` and `half_y` are half the line's width in the 2D view's units (it is given in real pixels).
///
/// # Safety
/// As `xrs_draw2d_pic`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_draw2d_line(m: *mut model_t, half_x: f32, half_y: f32, x1: f32, y1: f32, x2: f32, y2: f32, r: f32, g: f32, b: f32, a: f32) {
    static WHITE: [c_char; MAX_QPATH] = {
        let mut n = [0; MAX_QPATH];
        let mut i = 0;
        while i < 5 {
            n[i] = b"white"[i] as c_char;
            i += 1;
        }
        n
    };
    /// where the texture was last time
    static mut GUESS: c_int = 0;
    // a flat line gets its width vertically, a steep one horizontally
    let (ox, oy) = if ((x2 - x1) as f64).abs() > ((y2 - y1) as f64).abs() { (0.0, half_y) } else { (half_x, 0.0) };
    let color = &[r, g, b, a];
    // not the same texture as the white picture's: other texflags
    let surf = surface(m, texture(m, &WHITE, 0, 0, &mut *addr_of_mut!(GUESS)));
    let at = |x: f32, y: f32| Corner { x, y, s: 0.0, t: 0.0, color };
    quad(m, surf, 10.0, [at(x1 - ox, y1 - oy), at(x2 - ox, y2 - oy), at(x2 + ox, y2 + oy), at(x1 + ox, y1 + oy)]);
}
