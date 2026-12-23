// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c (R_Shadow_BounceGrid_UpdateSpacing) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The size and place of the grid.

use super::*;
use crate::sys::dlight_t;

/// What `xrs_bouncegrid_spacing` takes from globals (`xrs_bouncegrid_world_t`).
#[repr(C)]
pub struct GridWorld {
    /// the world lights (`dlight_t`); null if there is no world
    pub lights: *const memexpandablearray_t,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub vieworigin: Vec3,
    /// r_shadow_bouncegrid_dynamic_x/y/z
    pub dynamic: [i32; 3],
    /// vid.maxtexturesize_3d
    pub maxsize: i32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<GridWorld>() == 64 && core::mem::offset_of!(GridWorld, maxsize) == 56);

/// R_Shadow_BounceGrid_UpdateSpacing: sets everything about the grid's size in `state` but the number of pixels,
/// which is returned (the caller frees the old pixels if it changes).
///
/// # Safety
/// Both valid, `state` not aliased.
#[no_mangle]
pub unsafe extern "C" fn xrs_bouncegrid_spacing(state: *mut State, world: *const GridWorld) -> i32 {
    let (s, w) = (&mut *state, &*world);
    let spacing = s.settings.spacing;
    let ispacing = spacing.map(|v| 1.0 / v);

    let (mut mins, mut maxs);
    if w.lights.is_null() {
        (mins, maxs) = ([-1048576.0; 3], [1048576.0; 3]);
    } else {
        // the bounds of the lights, which can be much smaller than the world
        (mins, maxs) = ([0.0; 3], [0.0; 3]);
        let mut first = true;
        for (_, l) in records::<dlight_t>(&*w.lights) {
            let l = &(*l).rtlight;
            for i in 0..3 {
                mins[i] = if first { l.cullmins[i] } else { min(mins[i], l.cullmins[i]) };
                maxs[i] = if first { l.cullmaxs[i] } else { max(maxs[i], l.cullmaxs[i]) };
            }
            first = false;
        }
        for i in 0..3 {
            mins[i] = max(mins[i], w.mins[i]) + -2.0 * spacing[i];
            maxs[i] = min(maxs[i], w.maxs[i]) + 2.0 * spacing[i];
        }
    }

    // the size of all that, in whole pixels
    let limit = |c: i32| bound(4, c, w.maxsize);
    let count = |r: &[i32; 3]| r[0].wrapping_mul(r[1]).wrapping_mul(r[2]);
    let mut resolution: [i32; 3] = core::array::from_fn(|i| limit(simd::c_floor((maxs[i] - mins[i]) / spacing[i] + 0.5)));
    if !s.settings.staticmode && count(&w.dynamic) < count(&resolution) {
        // a dynamic grid can be smaller, then it is centered on the view
        resolution = w.dynamic.map(limit);
        mins = core::array::from_fn(|i| {
            let size = spacing[i] * resolution[i] as f32;
            (((w.vieworigin[i] * ispacing[i] + 0.5) as f64).floor() * spacing[i] as f64 - (0.5 * size) as f64) as f32
        });
    }
    let size: Vec3 = core::array::from_fn(|i| spacing[i] * resolution[i] as f32);

    s.createtexture = s.texture.is_null() || s.resolution != resolution || s.directional != s.settings.directionalshading;
    s.directional = s.settings.directionalshading;
    s.mins = mins;
    s.maxs = add(&mins, &size);
    s.size = size;
    s.spacing = spacing;
    s.ispacing = ispacing;
    s.resolution = resolution;
    s.pixelbands = if s.settings.directionalshading { 8 } else { 1 };
    s.pixelsperband = count(&resolution);
    s.bytesperband = s.pixelsperband.wrapping_mul(4);

    // world to texture coordinates
    let mut m = [[0.0; 4]; 4];
    for i in 0..3 {
        m[i][i] = 1.0 / size[i];
        m[i][3] = -mins[i] * m[i][i];
    }
    m[3][3] = 1.0;
    s.matrix = Matrix4x4 { m };
    s.pixelsperband.wrapping_mul(s.pixelbands)
}
