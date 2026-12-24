// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c (R_Shadow_DrawCoronas, R_BeginCoronaQuery, R_DrawCorona) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Coronas: the glow around a light that shows if the light itself can be seen.

use super::simd::prefetch;
use super::*;
use crate::sys::dlight_t;
use core::ffi::c_int;

/// Below this a color isn't worth a corona.
const FAINT: f64 = (1.0f32 / 256.0) as f64;

/// What the coronas take from the engine, and the engine functions they call (`xrs_coronas_t`).
#[repr(C)]
pub struct Coronas {
    pub view: *const View,
    /// r_shadow_worldlightsarray
    pub world: *const memexpandablearray_t,
    /// r_refdef.scene.lights
    pub dynamic: *const *mut rtlight_t,
    /// counts the pixels of a corona that are visible, if there is a query left: light, distance along the view, size
    pub query: unsafe extern "C" fn(*mut rtlight_t, f32, f32),
    /// after the queries, before anything is drawn
    pub queried: unsafe extern "C" fn(),
    /// hands the results of the light's query to the shader
    pub result: unsafe extern "C" fn(*const rtlight_t),
    /// whether a trace from the view to this point gets there
    pub sees: unsafe extern "C" fn(*const f32) -> bool,
    /// draws a corona: light, color, size, whether it is subtracted, whether it depends on `result`
    pub draw: unsafe extern "C" fn(*const rtlight_t, *const f32, f32, bool, bool),
    pub numdynamic: c_int,
    /// LIGHTFLAG_REALTIMEMODE or LIGHTFLAG_NORMALMODE
    pub lightflag: c_int,
    /// r_shadow_debuglight
    pub debuglight: c_int,
    /// r_coronas, r_coronas_occlusionsizescale
    pub intensity: f32,
    pub sizescale: f32,
    pub usequery: bool,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<Coronas>() == 88);

/// world lights to look at ahead
const AHEAD: usize = 4;

/// more visible world lights than this are looked for again
const MAX_SEEN: usize = 128;

/// The part of R_Shadow_DrawCoronas that goes through the lights: finds out which coronas are visible, then draws them.
///
/// # Safety
/// `c` valid with everything it points to.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_coronas(c: *const Coronas) {
    let c = &*c;
    let world = &*c.world;
    let forward = &(*c.view).forward;
    let eye = dot(&(*c.view).origin, forward);
    let begin = |light: *mut rtlight_t, chosen: bool| -> bool {
        let l = &mut *light;
        // hundreds of lights of a map are always at 0: don't write to each of them every frame
        if l.corona_visibility.to_bits() | l.corona_queryindex_visiblepixels | l.corona_queryindex_allpixels != 0 {
            l.corona_visibility = 0.0;
            l.corona_queryindex_visiblepixels = 0;
            l.corona_queryindex_allpixels = 0;
        }
        if l.flags & c.lightflag == 0 || l.corona <= 0.0 || !chosen || length(&l.currentcolor) < FAINT {
            return false;
        }
        let distance = dot(&l.shadoworigin, forward) - eye;
        if distance < 32.0 {
            return false;
        }
        if c.usequery {
            (c.query)(light, distance, l.radius * l.coronasizescale * c.sizescale);
        }
        // fades in from 32 to 64 units
        (*light).corona_visibility = bound(0.0, (distance - 32.0) / 32.0, 1.0);
        (*light).corona_visibility > 0.0
    };

    // the visible ones, so that there is no second look at all the others
    let mut seen = [core::ptr::null::<rtlight_t>(); MAX_SEEN];
    let mut visible = 0usize;
    let size = world.recordsize;
    for (i, light) in records::<dlight_t>(world) {
        let light = &raw mut (*light).rtlight;
        prefetch((&raw const (*light).flags).wrapping_byte_add(AHEAD * size));
        prefetch((&raw const (*light).corona_visibility).wrapping_byte_add(AHEAD * size));
        if begin(light, c.debuglight < 0 || c.debuglight == i as c_int) {
            if visible < MAX_SEEN {
                seen[visible] = light;
            }
            visible += 1;
        }
    }
    let dynamic = (0..c.numdynamic.max(0) as usize).map(|i| *c.dynamic.add(i));
    for light in dynamic.clone() {
        begin(light, true);
    }
    (c.queried)();

    for &light in &seen[..visible.min(MAX_SEEN)] {
        draw(c, light);
    }
    if visible > MAX_SEEN {
        for (_, light) in records::<dlight_t>(world).filter(|l| (*l.1).rtlight.corona_visibility > 0.0).skip(MAX_SEEN) {
            draw(c, &raw const (*light).rtlight);
        }
    }
    for light in dynamic {
        if (*light).corona_visibility > 0.0 {
            draw(c, light);
        }
    }
}

/// R_DrawCorona
unsafe fn draw(c: &Coronas, light: *const rtlight_t) {
    let l = &*light;
    let mut strength = l.corona * c.intensity * 0.25;
    let queried = l.corona_queryindex_visiblepixels != 0;
    if queried {
        (c.result)(light);
        strength *= l.corona_visibility;
    } else if !(c.sees)(l.shadoworigin.as_ptr()) {
        return;
    }
    let color = scale(&l.currentcolor, strength);
    if length(&color) > FAINT {
        // a light can take light away
        let negated = color[0] + color[1] + color[2] < 0.0;
        let color = if negated { color.map(|v| -v) } else { color };
        (c.draw)(light, color.as_ptr(), l.radius * l.coronasizescale, negated, queried);
    }
}
