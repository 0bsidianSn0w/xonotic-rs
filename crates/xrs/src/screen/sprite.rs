// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_sprites.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Where a sprite is and which way it faces (the first half of R_Model_Sprite_Draw_TransparentCallback). Labels, as
//! mods use them for waypoints, keep to the edge of the screen when they would be outside (r_track_sprites).

use super::max;
use crate::matrix::Matrix4x4;
use crate::particles::verts::sin_cos;
use crate::shadow::{cross, dot, length, ma, ma64, normalize, scale, sub, Vec3, View};
use crate::sys::cvar_t;
use core::ffi::c_int;

// SPR_* (r_sprites.c checks them)
const VP_PARALLEL_UPRIGHT: c_int = 0;
const FACING_UPRIGHT: c_int = 1;
const ORIENTED: c_int = 3;
const VP_PARALLEL_ORIENTED: c_int = 4;
const LABEL: c_int = 5;
const LABEL_SCALE: c_int = 6;
const OVERHEAD: c_int = 7;

// bits of r_track_sprites_flags
const ROTATE: c_int = 1;
const ROTATE_CONTINUOUSLY: c_int = 2;

// edges of the screen
const TOP: c_int = 1;
const LEFT: c_int = 2;
const BOTTOM: c_int = 3;
const RIGHT: c_int = 4;

const EPSILON: f32 = 1.0 / 32.0;
const MIN_EPSILON: f32 = 0.0001;

/// `xrs_sprite_env_t`: the view and the cvars
#[repr(C)]
pub struct Env {
    view: *const View,
    conwidth: *const cvar_t,
    conheight: *const cvar_t,
    label_scale: *const cvar_t,
    label_roundtopixels: *const cvar_t,
    track: *const cvar_t,
    track_flags: *const cvar_t,
    track_scalew: *const cvar_t,
    track_scaleh: *const cvar_t,
    overhead_perspective: *const cvar_t,
    overhead_pushback: *const cvar_t,
    overhead_scalex: *const cvar_t,
    overhead_scaley: *const cvar_t,
}

/// `xrs_sprite_t`: the hotspot, the directions (with their size), and how a label at the edge of the screen is turned
#[repr(C)]
pub struct Placed {
    pub origin: Vec3,
    pub left: Vec3,
    pub up: Vec3,
    /// 0 or the edge of the screen (TOP, ...)
    pub edge: c_int,
    /// from the center of the screen to it, in degrees
    pub angle: f32,
}
const _: () = assert!(size_of::<Placed>() == 44);

/// `mspriteframe_t`
#[repr(C)]
pub struct Frame {
    up: f32,
    down: f32,
    left: f32,
    right: f32,
}

/// Where a sprite of `kind` (SPR_*) is; an unknown kind is a normal one that faces the view plane.
///
/// # Safety
/// `env` and `matrix` (of the entity) valid, `out` writable.
#[no_mangle]
pub unsafe extern "C" fn xrs_sprite_place(env: *const Env, matrix: *const Matrix4x4, kind: c_int, size: f32, out: *mut Placed) {
    let env = &*env;
    let view = &*env.view;
    let m = &(*matrix).m;
    // toward the view, so that it isn't in a wall
    let org = sub(&[m[0][3], m[1][3], m[2][3]], &view.forward);
    let mut s = Placed { origin: org, left: [0.0; 3], up: [0.0; 3], edge: 0, angle: 0.0 };
    let f = &view.forward;
    match kind {
        // a vertical beam that faces the view plane, for flames and such
        VP_PARALLEL_UPRIGHT => {
            let scale = (size as f64 / ((f[0] * f[0] + f[1] * f[1]) as f64).sqrt()) as f32;
            s.left = [-f[1] * scale, f[0] * scale, 0.0];
            s.up = [0.0, 0.0, size];
        }
        // and one that faces the viewer
        FACING_UPRIGHT => {
            let d = sub(&org, &view.origin);
            let scale = (size as f64 / ((d[0] * d[0] + d[1] * d[1]) as f64).sqrt()) as f32;
            s.left = [d[1] * scale, -d[0] * scale, 0.0];
            s.up = [0.0, 0.0, size];
        }
        LABEL | LABEL_SCALE => label(env, view, kind, size, &mut s),
        // marks on walls
        ORIENTED => {
            s.left = [m[0][1], m[1][1], m[2][1]];
            s.up = [m[0][2], m[1][2], m[2][2]];
        }
        VP_PARALLEL_ORIENTED => {
            let to_view = |c: usize| core::array::from_fn(|i| m[0][c] * view.forward[i] + m[1][c] * view.left[i] + m[2][c] * view.up[i]);
            s.left = to_view(1);
            s.up = to_view(2);
        }
        OVERHEAD => overhead(env, view, size, &mut s),
        _ => {
            s.left = scale(&view.left, size);
            s.up = scale(&view.up, size);
        }
    }
    *out = s;
}

/// A label has a size on the screen, not in the world.
unsafe fn label(env: &Env, view: &View, kind: c_int, size: f32, s: &mut Placed) {
    let (conwidth, conheight) = ((*env.conwidth).integer, (*env.conheight).integer);
    let label_scale = (*env.label_scale).value;
    s.left = view.left;
    s.up = view.up;
    if (*env.track).integer != 0 {
        track(env, view, s);
    }
    let distance = dot(&view.forward, &s.origin) - dot(&view.forward, &view.origin);
    if kind == LABEL_SCALE {
        let pixel = 2.0 * size * distance * label_scale;
        s.left = scale(&s.left, pixel * view.frustum_x / conwidth as f32);
        s.up = scale(&s.up, pixel * view.frustum_y / conheight as f32);
        return;
    }
    let pixel = 2.0 * distance;
    // how many real pixels one of the label's gets: 1, 2 or 0 for its size in the HUD's pixels
    let mut whole = 0.0f32;
    if (*env.label_roundtopixels).integer != 0 {
        let hud = max(conwidth as f32 / view.width as f32, conheight as f32 / view.height as f32);
        let ratio = (hud as f64 / max(0.125, label_scale as f64)) as f32 as f64;
        // (the C's comparisons, which a NaN fails)
        whole = if ratio <= 0.6 {
            0.0
        } else if ratio <= 1.41 {
            1.0
        } else if ratio <= 3.33 {
            2.0
        } else {
            0.0
        };
    }
    if whole == 0.0 {
        s.left = scale(&s.left, pixel * view.frustum_x / conwidth as f32 * label_scale);
        s.up = scale(&s.up, pixel * view.frustum_y / conheight as f32 * label_scale);
        return;
    }
    s.left = scale(&s.left, pixel * view.frustum_x / (view.width as f32 * whole));
    s.up = scale(&s.up, pixel * view.frustum_y / (view.height as f32 * whole));
    if whole == 1.0 {
        // moved to the middle of a pixel
        let middle = ma(&view.origin, pixel, &view.forward);
        let off = |pixels: c_int, axis: &Vec3| {
            let at = (dot(&s.origin, axis) - dot(&middle, axis)) / dot(axis, axis);
            (0.5 - (pixels as f64 * 0.5 + at as f64 + 0.5) % 1.0) as f32
        };
        let (dx, dy) = (off(view.width, &s.left), off(view.height, &s.up));
        s.origin = core::array::from_fn(|i| 1.0 * s.origin[i] + dx * s.left[i] + dy * s.up[i]);
    }
}

/// SPR_OVERHEAD: leans back a little, for games seen from above
unsafe fn overhead(env: &Env, view: &View, size: f32, s: &mut Placed) {
    s.left = scale(&view.left, size * (*env.overhead_scalex).value);
    let scaley = size * (*env.overhead_scaley).value;
    s.up = scale(&view.up, scaley);
    let toward = normalize(&sub(&s.origin, &view.origin));
    let lean = ((*env.overhead_perspective).value as f64 * (1.0 - (dot(&toward, &view.forward) as f64).abs())) as f32;
    s.up[2] += lean;
    s.up = scale(&normalize(&s.up), scaley);
    let pushback = (*env.overhead_pushback).value;
    s.origin = core::array::from_fn(|i| s.origin[i] - toward[i] * pushback);
    s.up[2] = (s.up[2] as f64 + lean as f64 * 0.3) as f32;
    // a bit against the camera's rotation
    s.up = ma64(&s.up, 0.07, &view.forward);
    s.angle = lean;
}

/// R_TrackSprite: a label outside the view goes to the edge of the screen, around its hotspot.
unsafe fn track(env: &Env, view: &View, s: &mut Placed) {
    if !view.frustum[..4].iter().any(|p| p.diff(&s.origin) < -EPSILON) {
        return;
    }
    let distance = length(&sub(&s.origin, &view.origin)) as f32;
    let body = view.inverse_matrix.transform(&s.origin);
    let (bx, by) = (body[1] * view.frustum_y, body[2] * view.frustum_x);
    // divided by the greater one they are -1 to 1, and it is that edge
    let greater = if bx.abs() < by.abs() {
        s.edge = if by < 0.0 { BOTTOM } else { TOP };
        by.abs()
    } else {
        s.edge = if bx < 0.0 { RIGHT } else { LEFT };
        bx.abs()
    };
    let greater = if greater < MIN_EPSILON { MIN_EPSILON } else { greater };
    let (x, y) = (bx / greater, by / greater);

    // as far away as it is: d so that d*d + (d*fx*x*ax)^2 + (d*fy*y*ay)^2 is its distance squared
    let ax = (1.0 / length(&s.left)) as f32;
    let ay = (1.0 / length(&s.up)) as f32;
    let (fx, fy) = (view.frustum_x, view.frustum_y);
    let d = ((distance * distance) as f64 / (1.0 + (fx * fx * x * x * ax * ax) as f64 + (fy * fy * y * y * ay * ay) as f64)).sqrt() as f32;
    let ahead = ma(&view.origin, d, &view.forward);
    let aside = ma(&ahead, d * fx * x * ax, &s.left);
    s.origin = ma(&aside, d * fy * y * ay, &s.up);

    if (*env.track_flags).integer & ROTATE_CONTINUOUSLY != 0 {
        // outwards, so y is negated
        s.angle = (((-y / x) as f64).atan() * 180.0 / core::f64::consts::PI) as f32;
        if x < 0.0 {
            s.angle += 180.0;
        }
    }
    s.left = scale(&s.left, (*env.track_scalew).value);
    s.up = scale(&s.up, (*env.track_scaleh).value);
}

/// Matrix4x4_CreateRotate and Matrix4x4_Transform of two vectors
fn rotate(angle: f64, axis: &Vec3, a: &Vec3, b: &Vec3) -> (Vec3, Vec3) {
    let [x, y, z] = axis.map(|v| v as f64);
    let mut len = x * x + y * y + z * z;
    if len != 0.0 {
        len = 1.0 / len.sqrt();
    }
    let (x, y, z) = (x * len, y * len, z * len);
    let (s, c) = sin_cos(angle * (-core::f64::consts::PI / 180.0));
    let row = |r: [f64; 3]| [r[0] as f32, r[1] as f32, r[2] as f32, 0.0];
    let m = Matrix4x4 {
        m: [
            row([x * x + c * (1.0 - x * x), x * y * (1.0 - c) + z * s, z * x * (1.0 - c) - y * s]),
            row([x * y * (1.0 - c) - z * s, y * y + c * (1.0 - y * y), y * z * (1.0 - c) + x * s]),
            row([z * x * (1.0 - c) + y * s, y * z * (1.0 - c) - x * s, z * z + c * (1.0 - z * z)]),
            [0.0, 0.0, 0.0, 1.0],
        ],
    };
    (m.transform(a), m.transform(b))
}

/// R_RotateSprite: turns a label at the edge of the screen so that `frame` points there from its hotspot.
///
/// # Safety
/// As `xrs_sprite_place`; `s` from it, `frame` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_sprite_rotate(env: *const Env, frame: *const Frame, s: *mut Placed) {
    let (s, frame) = (&mut *s, &*frame);
    let flags = (*(*env).track_flags).integer;
    if flags & ROTATE == 0 {
        // down by its height at the top, where it would be invisible
        if s.edge == TOP {
            s.origin = ma64(&s.origin, -((frame.up as f64).abs() + (frame.down as f64).abs()), &s.up);
        }
        return;
    }
    let to_edge = match s.edge {
        TOP => -90.0f32,
        LEFT => 0.0,
        BOTTOM => 90.0,
        RIGHT => 180.0,
        _ => return,
    };
    let dir = [frame.right + frame.left, frame.down + frame.up];
    // the hotspot is the center
    if dir[0] < MIN_EPSILON && dir[1] < MIN_EPSILON {
        return;
    }
    let mut angle = (((dir[1] / dir[0]) as f64).atan() * 180.0 / core::f64::consts::PI) as f32;
    if dir[0] < 0.0 {
        angle += 180.0;
    }
    let to = if flags & ROTATE_CONTINUOUSLY != 0 { s.angle } else { to_edge };
    (s.up, s.left) = rotate((to - angle) as f64, &cross(&s.up, &s.left), &s.up, &s.left);
}
