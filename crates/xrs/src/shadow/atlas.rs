// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_shared.c (Mod_AllocLightmap_*) and engine/r_shadow.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The shadowmap atlas: a rectangle packer (also used for lightmaps), shadowmap sizes and the layout per frame.

use super::simd::c_int64;
use super::*;

/// `mod_alloclightmap_row_t`: a row of blocks of one height
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Row {
    /// where the row is, -1 if there is none
    pub y: i32,
    /// how much of it is in use
    pub x: i32,
}

/// `mod_alloclightmap_state_t`
#[repr(C)]
pub struct Packer {
    pub width: i32,
    pub height: i32,
    pub current_y: i32,
    /// `height` rows, by the height of their blocks
    pub rows: *mut Row,
}
const _: () = assert!(core::mem::size_of::<Row>() == 8 && core::mem::offset_of!(Packer, rows) == 16);

impl Packer {
    /// # Safety
    /// `rows` points to `height` rows not in use elsewhere
    unsafe fn rows(&mut self) -> &mut [Row] {
        if self.height <= 0 {
            return &mut [];
        }
        core::slice::from_raw_parts_mut(self.rows, self.height as usize)
    }

    /// # Safety
    /// as `rows`
    unsafe fn reset(&mut self) {
        self.current_y = 0;
        self.rows().fill(Row { y: -1, x: 0 });
    }

    /// # Safety
    /// as `rows`
    unsafe fn block(&mut self, w: i32, h: i32) -> Option<[i32; 2]> {
        let (width, height, current_y) = (self.width, self.height, self.current_y);
        let rows = self.rows();
        let fits = |r: &Row| r.y >= 0 && r.x.wrapping_add(w) <= width;
        let mut i = usize::try_from(h).ok().filter(|&h| h <= rows.len())?;
        if !rows.get(i).is_some_and(fits) {
            let bottom = current_y.wrapping_add(h);
            if bottom <= height {
                // a new row below the others
                self.current_y = bottom;
                match self.rows().get_mut(i) {
                    Some(r) => *r = Row { y: current_y, x: w },
                    // as high as the texture: there is no such row, and no need for one, as the texture is full
                    // now (the C reads and writes one past the end of the rows here)
                    None => (),
                }
                return Some([0, current_y]);
            }
            // any row high enough with space left
            i += rows[i..].iter().position(fits)?;
        }
        let r = &mut rows[i];
        let at = [r.x, r.y];
        r.x = r.x.wrapping_add(w);
        Some(at)
    }
}

/// Mod_AllocLightmap_Reset: empties the texture.
///
/// # Safety
/// `state` set up by Mod_AllocLightmap_Init and not aliased.
#[no_mangle]
pub unsafe extern "C" fn xrs_atlas_reset(state: *mut Packer) {
    (*state).reset()
}

/// Mod_AllocLightmap_Block: finds room for a block; false (outputs untouched) if there is none.
///
/// # Safety
/// `state` set up by Mod_AllocLightmap_Init and not aliased, `outx` and `outy` writable.
#[no_mangle]
pub unsafe extern "C" fn xrs_atlas_block(state: *mut Packer, width: i32, height: i32, outx: *mut i32, outy: *mut i32) -> bool {
    let Some([x, y]) = (*state).block(width, height) else {
        return false;
    };
    *outy = y;
    *outx = x;
    true
}

/// The size of a shadowmap side by the light's radius and distance to the view.
///
/// # Safety
/// `light` valid, `vieworigin` 3 floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_sidesize(light: *const rtlight_t, vieworigin: *const Vec3, precision: f32, minsize: i32, maxsize: i32, border: i32) -> i32 {
    let (l, eye) = (&*light, &*vieworigin);
    let nearest: Vec3 = core::array::from_fn(|i| bound(l.cullmins[i], eye[i], l.cullmaxs[i]));
    let distance = length(&sub(&nearest, eye)) as f32;
    let size = c_int64((l.radius * precision) as f64 / (max(1.0, distance / l.radius) as f64).sqrt());
    bound(border, bound(minsize, size, maxsize), maxsize)
}

/// Gives every light with shadows its place in the atlas, all of them at half the size as often as needed until they
/// fit. A light that doesn't fit after 16 rounds gets size 0. If `modelsize` isn't 0, that much is taken for
/// r_shadows 2 first.
///
/// # Safety
/// `state` set up by Mod_AllocLightmap_Init, `lights` points to `numlights` valid lights, nothing aliased.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_packatlas(state: *mut Packer, lights: *const *mut rtlight_t, numlights: i32, border: i32, texturesize: i32, modelsize: i32, modelx: *mut i32, modely: *mut i32) {
    let state = &mut *state;
    for lod in 0..16 {
        let mut failed = false;
        state.reset();
        if modelsize != 0 {
            xrs_atlas_block(state, modelsize, modelsize, modelx, modely);
        }
        for i in 0..numlights.max(0) as usize {
            let l = &mut **lights.add(i);
            if !l.castshadows {
                continue;
            }
            let size = bound(border, l.shadowmapsidesize >> lod, texturesize);
            // 2 by 3 sides, twice if there are entities that don't shadow themselves
            let width = size.wrapping_mul(if l.cached_numshadowentities_noselfshadow != 0 { 4 } else { 2 });
            match state.block(width, size.wrapping_mul(3)) {
                Some(at) => {
                    l.shadowmapatlasposition = at;
                    l.shadowmapatlassidesize = size;
                }
                None => {
                    l.shadowmapatlassidesize = 0;
                    failed = true;
                }
            }
        }
        if !failed {
            break;
        }
    }
}
