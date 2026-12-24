// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_main.c (CL_ClearState, CL_ExpandEntities, CL_ExpandCSQCRenderEntities) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The client's state at the start of a level. The engine allocates, as it owns the memory pools.

use super::*;
use crate::clents::DEFAULT;

/// Clears `cl` for a new level and sets what doesn't start as 0, sizes of the arrays to allocate included.
///
/// # Safety
/// `cl` is the client's state; nothing it points to is in use.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_reset(cl: *mut client_state_t, drawworld: bool, nexuiz: bool) {
    core::ptr::write_bytes(cl, 0, 1);
    let cl = &mut *cl;
    // the view zoom isn't interpolated from the last level's
    cl.mviewzoom = [1.0; 2];
    cl.sensitivityscale = 1.0;
    cl.csqc_vidvars.drawworld = drawworld;
    cl.csqc_vidvars.drawenginesbar = true;
    cl.csqc_vidvars.drawcrosshair = true;
    // the same memory as floats
    cl.statsf = cl.stats.as_mut_ptr() as *mut f32;

    cl.max_entities = 256; // MAX_ENTITIES_INITIAL
    cl.max_static_entities = 4096; // MAX_STATICENTITIES
    cl.max_effects = 256; // MAX_EFFECTS
    cl.max_beams = 256; // MAX_BEAMS
    cl.max_dlights = MAX_DLIGHTS as c_int;
    cl.max_lightstyle = MAX_LIGHTSTYLES as c_int;
    cl.max_brushmodel_entities = 32768; // MAX_EDICTS
    cl.max_particles = 8192; // MAX_PARTICLES_INITIAL

    cl.playerstandmins = [-16.0, -16.0, -24.0];
    cl.playerstandmaxs = [16.0, 16.0, if nexuiz { 45.0 } else { 24.0 }];
    cl.playercrouchmins = [-16.0, -16.0, -24.0];
    cl.playercrouchmaxs = [16.0, 16.0, if nexuiz { 25.0 } else { 24.0 }];

    // no frame can be a delta to one of the last level
    cl.qw_deltasequence = [u32::MAX; 64];
}

/// The states of new entities `from`..`to`: not all 0.
///
/// # Safety
/// `entities` has `to` of them.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_default_states(entities: *mut entity_t, from: c_int, to: c_int) {
    for i in from.max(0)..to {
        let e = entities.add(i as usize);
        (*e).state_baseline = DEFAULT;
        (*e).state_previous = DEFAULT;
        (*e).state_current = DEFAULT;
    }
}

/// The scene can have pointers to CSQC entities already when their array of `count` moves from `old` to `new`.
///
/// # Safety
/// `scene` is the engine's; the old array is only compared with.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_moved_csqc(scene: *mut Scene, old: *const entity_render_t, count: c_int, new: *mut entity_render_t) {
    let (start, size) = (old as usize, count as usize * size_of::<entity_render_t>());
    for i in 0..(*scene).numentities.max(0) as usize {
        let p = (*scene).entities.add(i);
        let offset = (*p as usize).wrapping_sub(start);
        if offset < size {
            *p = new.byte_add(offset);
        }
    }
}
