// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c (R_Shadow_PrepareModelShadows, R_Shadow_DrawModelShadowMaps) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The orthographic shadow view of r_shadows 2: one direction for all models, centered in front of the view.

use super::*;

/// The axes and center of the shadow view. `dir` (the shadow direction, normalized here) and `focus` (offset right,
/// up and back from the view) come from cvars; `forward`, `right` and `origin` are set. Returns how much the view
/// looks along the shadows, 1 if there is a focus.
///
/// # Safety
/// `view` valid, all vectors 3 floats, the outputs distinct.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_modelaxes(view: *const View, dir: *mut Vec3, focus: *const Vec3, forward: *mut Vec3, right: *mut Vec3, origin: *mut Vec3) -> f32 {
    let (view, focus) = (&*view, &*focus);
    let d = normalize(&*dir);
    let (dot1, dot2) = (dot(&view.forward, &d), dot(&view.up, &d));
    // the view's forward or up without its part along the shadows, whichever has more left
    let f = normalize(&if dot1.abs() <= dot2.abs() { ma(&view.forward, -dot1, &d) } else { ma(&view.up, -dot2, &d) });
    *dir = d;
    *forward = f;
    *right = cross(&d, &f);
    let o = ma(&view.right.map(|v| focus[0] * v), focus[1], &view.up);
    *origin = add(&ma(&o, -focus[2], &view.forward), &view.origin);
    if focus.iter().any(|&v| v != 0.0) {
        1.0
    } else {
        dot1
    }
}

/// The box around everything that can cast a shadow into the shadow view (`radius` to each side of `origin`,
/// `distance` along `dir`).
///
/// # Safety
/// All vectors 3 floats, the outputs distinct.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_modelbox(origin: *const Vec3, dir: *const Vec3, forward: *const Vec3, right: *const Vec3, distance: f32, radius: f32, mins: *mut Vec3, maxs: *mut Vec3) {
    let (o, d, f, r) = (&*origin, &*dir, &*forward, &*right);
    let wide = |v: f32| v.abs() as f64;
    for i in 0..3 {
        // in double, as the C's fabs makes it
        let along = distance as f64 * wide(d[i]);
        let across = radius as f64 * (wide(f[i]) + wide(r[i]));
        (*mins)[i] = (o[i] as f64 - along - across) as f32;
        (*maxs)[i] = (o[i] as f64 + along + across) as f32;
    }
}
