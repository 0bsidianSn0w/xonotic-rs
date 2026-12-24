// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/view.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! v_isometric: plays normal games from above, without perspective.

use crate::clmain::view::place;
use crate::matrix::Matrix4x4;
use crate::shadow::View;

/// `xrs_isometric_t`: the cvars
#[repr(C)]
pub struct Isometric {
    axes: [[f32; 3]; 3],
    offset: [f32; 3],
    angles: [f32; 3],
    /// along the view's own directions
    relative: [f32; 3],
    verticalfov: f32,
    locked: bool,
    culling: bool,
}
const _: () = assert!(size_of::<Isometric>() == 80);

/// V_MakeViewIsometric: turns the camera so that forward is up on the screen (the caller swaps the faces to cull).
///
/// # Safety
/// `view` and `iso` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_screen_isometric(view: *mut View, iso: *const Isometric, viewzoom: f32, pixelheight: f32, scale_x: f32, scale_y: f32) {
    let (view, iso) = (&mut *view, &*iso);
    view.useperspective = 0;
    view.usevieworiginculling = iso.culling as i32;
    let y = iso.verticalfov * viewzoom;
    view.frustum_x = y * view.width as f32 / view.height as f32 / pixelheight * scale_x;
    view.frustum_y = y * scale_y;
    // used by VM_CL_R_SetView
    (view.ortho_x, view.ortho_y) = (view.frustum_x, view.frustum_y);

    let m = &mut view.matrix;
    if iso.locked {
        // only its position
        for (r, row) in m.m.iter_mut().enumerate() {
            *row = core::array::from_fn(|c| if c == 3 && r < 3 { row[3] } else { (r == c) as u8 as f32 });
        }
    }
    let [x, y, z] = &iso.axes;
    let axes = Matrix4x4 { m: [[x[0], y[0], z[0], 0.0], [x[1], y[1], z[1], 0.0], [x[2], y[2], z[2], 0.0], [0.0, 0.0, 0.0, 1.0]] };
    *m = m.concat(&axes).concat(&place(iso.offset, iso.angles, 1.0));
    let [rx, ry, rz] = iso.relative;
    for row in &mut m.m[..3] {
        row[3] = 1.0 * row[3] + rx * row[0] + ry * row[1] + rz * row[2];
    }
    m.m[3] = [0.0, 0.0, 0.0, 1.0];
}
