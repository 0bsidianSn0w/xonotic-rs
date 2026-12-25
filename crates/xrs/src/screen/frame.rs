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

//! What CL_UpdateScreen and SCR_DrawScreen work out each frame.

use super::{bound, max, min};
use crate::msg::write::c_int_f64;
use crate::shadow::View;
use crate::v4::c_int;
use core::f64::consts::{E, PI};
use core::ptr::addr_of_mut;

/// `xrs_screen_size_t`: what the size of the view depends on
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Size {
    /// of the window
    width: i32,
    height: i32,
    /// 0: one view, 1: side by side, 2: halves next to each other, 3: halves over each other
    stereo: i32,
    /// the second of the two views
    second: i32,
    viewsize: f32,
    letterbox: f32,
    pixelheight: f32,
    fov: f32,
    viewzoom: f32,
    scale_x: f32,
    scale_y: f32,
}
const _: () = assert!(size_of::<Size>() == 44);

/// what comes out
#[derive(Clone, Copy)]
struct Area {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    /// horizontal and vertical
    frustum: [f32; 2],
    ortho: [f32; 2],
}

/// The view's rectangle and field of view (from SCR_DrawScreen). It is the same as in the last frame unless the
/// window or the zoom changes.
///
/// # Safety
/// `view` and `s` valid; main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_screen_view(view: *mut View, s: *const Size) {
    static mut LAST: ([u32; 11], Area) = ([0; 11], Area { x: 0, y: 0, width: 0, height: 0, frustum: [0.0; 2], ortho: [0.0; 2] });
    let last = &mut *addr_of_mut!(LAST);
    let key: [u32; 11] = core::mem::transmute(*s);
    // (a window has a width, so the first one differs)
    if key != last.0 {
        *last = (key, area(&*s));
    }
    let (view, a) = (&mut *view, &last.1);
    (view.x, view.y, view.z) = (a.x, a.y, 0);
    (view.width, view.height, view.depth) = (a.width, a.height, 1);
    view.useperspective = 1;
    [view.frustum_x, view.frustum_y] = a.frustum;
    [view.ortho_x, view.ortho_y] = a.ortho;
}

fn area(s: &Size) -> Area {
    let size = min((s.viewsize as f64 * (1.0 / 100.0)) as f32, 1.0);
    let (w, h) = (s.width as f32 * size, s.height as f32 * size);
    let open = 1.0 - bound(0.0, s.letterbox, 100.0) / 100.0;
    let (mut x, mut y);
    let (width, height);
    match s.stereo {
        1 => {
            width = c_int_f64(w as f64 / 2.5);
            height = c_int_f64(h as f64 / 2.5 * open as f64);
            x = c_int_f64((s.width as f64 - width as f64 * 2.5) * 0.5);
            y = s.height.wrapping_sub(height) / 2;
            if s.second != 0 {
                x = x.wrapping_add(c_int_f64(width as f64 * 1.5));
            }
        }
        2 => {
            width = c_int(w / 2.0);
            height = c_int(h * open);
            x = c_int_f64((s.width as f64 - width as f64 * 2.0) / 2.0);
            y = s.height.wrapping_sub(height) / 2;
            if s.second != 0 {
                x = x.wrapping_add(width);
            }
        }
        3 => {
            width = c_int(w);
            height = c_int(h * open / 2.0);
            x = s.width.wrapping_sub(width) / 2;
            y = c_int_f64((s.height as f64 - height as f64 * 2.0) / 2.0);
            if s.second != 0 {
                y = y.wrapping_add(height);
            }
        }
        _ => {
            width = c_int(w);
            height = c_int(h * open);
            x = s.width.wrapping_sub(width) / 2;
            y = s.height.wrapping_sub(height) / 2;
        }
    }

    // the fov is the vertical one of a 4:3 screen, so wide screens see more
    let fov = ((s.fov as f64 * PI / 360.0).tan() * (3.0 / 4.0) * s.viewzoom as f64) as f32;
    let frustum = [fov * width as f32 / height as f32 / s.pixelheight * s.scale_x, fov * s.scale_y];
    // used as angles by VM_CL_R_SetView
    let angle = |t: f32| ((t as f64).atan() * (360.0 / PI)) as f32;
    Area { x, y, width, height, frustum, ortho: frustum.map(angle) }
}

/// `xrs_screen_minfps_t`: the cl_minfps cvars
#[repr(C)]
pub struct MinFps {
    fps: f32,
    fade: f32,
    qualitymax: f32,
    qualitymin: f32,
    multiply: f32,
    hysteresis: f32,
    stepmax: f32,
}

/// cl_minfps: lowers the quality while frames take too long. `drawtime` is the smoothed time of a frame, `delta` the
/// time of the last one.
///
/// # Safety
/// All valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_screen_quality(quality: *mut f64, drawtime: *mut f64, delta: f64, c: *const MinFps) {
    let (quality, drawtime, c) = (&mut *quality, &mut *drawtime, &*c);
    *drawtime += (delta - *drawtime) * c.fade as f64;
    let target = 1.0 / c.fps as f64;
    let unchanged = *quality * c.hysteresis as f64;
    let mut adjust = (target - *drawtime) * (*quality / *drawtime * c.multiply as f64);
    // better only if there is some room
    if adjust > 0.0 {
        adjust = max(0.0, adjust - unchanged);
    }
    *quality += bound(-c.stepmax as f64, adjust, c.stepmax as f64);
    *quality = bound(max(0.01, c.qualitymin as f64), *quality, c.qualitymax as f64);
}

/// The changing color 15 of Nexuiz and Xonotic, for pants and shirts.
///
/// # Safety
/// Both writable.
#[no_mangle]
pub unsafe extern "C" fn xrs_screen_rainbow(time: f64, pants: *mut [u8; 3], shirt: *mut [u8; 3]) {
    let wave = |at: f64, phase: f64| c_int_f64(128.0 + 127.0 * (at + phase * PI / 3.0).sin()) as u8;
    let (slow, slower) = (time / E, time / PI);
    *pants = [wave(slow, 0.0), wave(slow, 2.0), wave(slow, 4.0)];
    *shirt = [wave(slower, 5.0), wave(slower, 3.0), wave(slower, 1.0)];
}
