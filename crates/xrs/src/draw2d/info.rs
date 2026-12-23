// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), David Knapp (Cloudwalk)
// and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sbar.c (Sbar_ShowFPS) of DarkPlaces; the original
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
//! The info lines at the lower right: frame rate, speed, sound statistics and so on. The C asks the engine for what
//! goes into them and hands it over in one record.

use super::hud::env;
use crate::msg::write::c_int_f64;
use crate::v4::c_int as c_int_f32;
use core::ffi::{c_char, c_int};
use core::ptr::null_mut;

/// the highest speeds of the last 3 seconds; times in seconds
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TopSpeed {
    /// with and without the vertical part
    pub speed: [f64; 2],
    pub time: [i64; 2],
    /// when topspeed was last shown
    pub shown: i64,
}

/// xrs_sbar_info_t of sbar.c
#[repr(C)]
pub struct Info {
    pub top: *mut TopSpeed,
    /// r_draw2d_force: the frame rate is drawn even if r_draw2d is off
    pub force: *mut bool,
    /// time(NULL)
    pub now: i64,
    pub framerate: f64,
    pub td_time: f64,
    pub td_minfps: f64,
    pub td_avgfps: f64,
    pub td_maxfps: f64,
    /// lines the engine has text for, null if they are off
    pub time_text: *const c_char,
    pub date_text: *const c_char,
    pub texture_text: *const c_char,
    pub entity_text: *const c_char,
    // cvars
    pub showfps: c_int,
    pub showblur: c_int,
    pub showsound: c_int,
    pub showspeed: c_int,
    pub showtopspeed: c_int,
    pub info_pos: c_int,
    pub speed_factor: f32,
    pub blur: f32,
    pub velocity: [f32; 3],
    /// mixed sounds, all sounds, latency
    pub sound: [c_int; 3],
    pub timedemo: c_int,
    pub td_frames: c_int,
    pub td_avgcount: c_int,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<Info>() == 168);

/// get_showspeed_unit: factor and name of the unit a cvar selects
fn speed_unit(info: &Info, unit: c_int) -> (f64, *const c_char) {
    let unit = if unit < 0 { info.showspeed } else { unit };
    // meters per second; cl_showspeed_factor is in centimeters
    let factor = info.speed_factor as f64 * 0.01;
    let (f, name) = match unit {
        2 => (factor, c"m/s"),
        3 => (factor * 3.6, c"km/h"),
        4 => (factor * 3.6 * 0.6213711922, c"mph"),
        5 => (factor * 3.6 * 0.539957, c"knots"),
        _ => (1.0, c"qu/s"),
    };
    (f, name.as_ptr())
}

/// Sbar_ShowFPS
///
/// # Safety
/// The pointers of `info` are valid, texts NUL-terminated or null. Main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_sbar_showfps(info: &Info) {
    const SCALE: f32 = 12.0;
    let e = env();
    let print = e.snprintf;
    // the C's buffer sizes: what doesn't fit is cut off
    let (mut fps, mut demo1, mut demo2, mut blur, mut sound, mut speed) = ([0 as c_char; 32], [0 as c_char; 32], [0 as c_char; 32], [0 as c_char; 32], [0 as c_char; 32], [0 as c_char; 32]);
    let mut topspeed = [0 as c_char; 48];
    let mut lines = 0;

    let slow = info.showfps != 0 && info.framerate < 1.0;
    if info.showfps != 0 {
        if info.showfps == 2 {
            print(fps.as_mut_ptr(), fps.len(), c"%7.3f mspf".as_ptr(), 1000.0 / info.framerate);
        } else if slow {
            print(fps.as_mut_ptr(), fps.len(), c"%4i spf".as_ptr(), c_int_f64(1.0 / info.framerate + 0.5));
        } else {
            print(fps.as_mut_ptr(), fps.len(), c"%4i fps".as_ptr(), c_int_f64(info.framerate + 0.5));
        }
        lines += 1;
        if info.timedemo != 0 {
            print(demo1.as_mut_ptr(), demo1.len(), c"frame%4i %f".as_ptr(), info.td_frames, info.td_time);
            print(demo2.as_mut_ptr(), demo2.len(), c"%i seconds %3.0f/%3.0f/%3.0f fps".as_ptr(), info.td_avgcount, info.td_minfps, info.td_avgfps / info.td_avgcount.max(1) as f64, info.td_maxfps);
            lines += 2;
        }
    }
    for text in [info.time_text, info.date_text, info.texture_text, info.entity_text] {
        lines += c_int::from(!text.is_null());
    }
    if info.showblur != 0 {
        print(blur.as_mut_ptr(), blur.len(), c"%3i%% blur".as_ptr(), c_int_f32(info.blur * 100.0));
        lines += 1;
    }
    if info.showsound != 0 {
        let [mixed, total, latency] = info.sound;
        print(sound.as_mut_ptr(), sound.len(), c"%4i/4%i at %3ims".as_ptr(), mixed, total, latency);
        lines += 1;
    }
    if info.showspeed != 0 || info.showtopspeed != 0 {
        let v = info.velocity;
        // summed in float, the root in double
        let now = [((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) as f64).sqrt(), ((v[0] * v[0] + v[1] * v[1]) as f64).sqrt()];
        if info.showspeed != 0 {
            let (f, unit) = speed_unit(info, info.showspeed);
            print(speed.as_mut_ptr(), speed.len(), c"%.0f (%.0f) %s".as_ptr(), f * now[0], f * now[1], unit);
            lines += 1;
        }
        if info.showtopspeed != 0 {
            let (f, unit) = speed_unit(info, info.showtopspeed);
            let top = &mut *info.top;
            // red while an older top speed is shown
            let mut color = [c"^1".as_ptr(); 2];
            for i in 0..2 {
                if now[i] >= top.speed[i] || top.shown - top.time[i] > 3 {
                    top.speed[i] = now[i];
                    top.time[i] = info.now;
                    color[i] = c"^xf88".as_ptr();
                }
            }
            let end = c"^xf88".as_ptr();
            print(topspeed.as_mut_ptr(), topspeed.len(), c"%s%.0f%s (%s%.0f%s) %s".as_ptr(), color[0], f * top.speed[0], end, color[1], f * top.speed[1], end, unit);
            top.shown = info.now;
            lines += 1;
        }
    }
    if lines == 0 {
        return;
    }

    let conwidth = (*e.conwidth).integer as f32;
    let mut y = ((*e.conheight).integer - info.info_pos) as f32 - lines as f32 * SCALE;
    let font = (*e.fonts).add(6); // FONT_INFOBAR
    let texts = [
        sound.as_ptr(), fps.as_ptr(), demo1.as_ptr(), demo2.as_ptr(), info.time_text, info.date_text, speed.as_ptr(), topspeed.as_ptr(), blur.as_ptr(),
        info.texture_text, info.entity_text,
    ];
    const FPS: usize = 1;
    const TOPSPEED: usize = 7;
    for (i, text) in texts.into_iter().enumerate() {
        if text.is_null() || *text == 0 {
            continue;
        }
        if i == FPS {
            *info.force = true;
        }
        let ignorecolors = i != TOPSPEED;
        let x = conwidth - (e.text_width)(text, 0, SCALE, SCALE, ignorecolors, font);
        (e.fill)(x, y, conwidth - x, SCALE, 0.0, 0.0, 0.0, 0.5, 0);
        let other = if i == FPS && slow { 0.0 } else { 1.0 };
        (e.string)(x, y, text, 0, SCALE, SCALE, 1.0, other, other, 1.0, 0, null_mut(), ignorecolors, font);
        if i == FPS {
            *info.force = false;
        }
        y += SCALE;
    }
}
