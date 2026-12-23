// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_parse.c (CL_MoveLerpEntityStates) and cl_main.c (CL_LerpPoint, CL_LerpPlayer) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! From states to interpolation: where the next interpolation of an entity starts and ends when a new state arrives,
//! and how far between the last two messages a frame is.

use super::angles::dot;
use super::*;

/// CL_MoveLerpEntityStates: call after state_current has moved to state_previous and the new state is in place.
///
/// # Safety
/// `cl` is the client's state, `ent` one of its entities.
#[inline]
pub(super) unsafe fn move_states(cl: *const client_state_t, ent: *mut entity_t) {
    let (time, mtime1) = ((*cl).time, (*cl).mtime[1]);
    let (cur, prev) = (&(*ent).state_current, &(*ent).state_previous);
    let p = &mut (*ent).persistent;
    let blend = &mut (*ent).render.framegroupblend;
    let frame = cur.frame as c_int;

    // where it is now, without a way there
    let jump = |p: &mut entity_persistent_t| {
        p.lerpdeltatime = 0.0;
        p.lerpstarttime = mtime1 as f32;
        p.oldorigin = cur.origin;
        p.oldangles = cur.angles;
        p.neworigin = cur.origin;
        p.newangles = cur.angles;
        p.trail_allowed = false;
    };
    // a new part of the way, from where the last one ended
    let step = |p: &mut entity_persistent_t| {
        p.oldorigin = p.neworigin;
        p.oldangles = p.newangles;
        p.neworigin = cur.origin;
        p.newangles = cur.angles;
    };
    let start_animation = |blend: &mut [framegroupblend_t; 4]| {
        blend[0] = framegroupblend_t { frame, lerp: 1.0, start: time };
        blend[1] = framegroupblend_t { frame, lerp: 0.0, start: time };
    };
    let next_animation = |blend: &mut [framegroupblend_t; 4]| {
        blend[1] = blend[0];
        blend[1].lerp = 1.0;
        blend[0] = framegroupblend_t { frame, lerp: 0.0, start: time };
    };
    let toggled = |bit: c_int| (prev.effects ^ cur.effects) & bit != 0;
    let sub = |a: &[f32; 3], b: &[f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];

    if prev.active == ACTIVE_NOT || prev.modelindex != cur.modelindex {
        // a new entity
        jump(p);
        start_animation(blend);
        (*ent).render.shadertime = time;
        p.muzzleflash = 0.0;
    } else if toggled(EF_TELEPORT_BIT) {
        // teleported, or its animation starts again: this bit only changes for those
        jump(p);
        start_animation(blend);
    } else if toggled(EF_RESTARTANIM_BIT) {
        // (the move is left as it was)
        next_animation(blend);
    } else {
        let odelta = sub(&cur.origin, &p.neworigin);
        let odelta2 = dot(&odelta, &odelta);
        if odelta2 > 1000.0 * 1000.0
            // finds teleports, but not angles that stay fixed, as when spectating
            || ((*cl).fixangle[0] && !(*cl).fixangle[1])
            || prev.tagindex != cur.tagindex
            || prev.tagentity != cur.tagentity
        {
            jump(p);
        } else if cur.flags as c_int & RENDER_STEP != 0 {
            // monsters move in steps with pauses between them
            let adelta = sub(&cur.angles, &p.newangles);
            if (odelta2 + dot(&adelta, &adelta)) as f64 > 0.01 {
                p.lerpdeltatime = boundd(0.0, mtime1 - p.lerpstarttime as f64, 0.1) as f32;
                p.lerpstarttime = mtime1 as f32;
                step(p);
            }
        } else {
            p.lerpstarttime = prev.time as f32;
            p.lerpdeltatime = boundd(0.0, cur.time - prev.time, 0.1) as f32;
            step(p);
        }
    }
    if cur.effects & EF_MUZZLEFLASH != 0 {
        p.muzzleflash = 1.0;
    }
    if toggled(EF_RESTARTANIM_BIT) {
        // (a second time if this was the case above, so that both animations are the new one)
        next_animation(blend);
    }
}

/// CL_LerpPoint: how far between the last two messages the client is, 1 being the newer one; sets cl.time where it
/// has to be between the two.
///
/// # Safety
/// `cl` is the client's state.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_lerp_point(cl: *mut client_state_t, syncbound: bool, lerpexcess: f32) -> f32 {
    let [new, old] = (*cl).mtime;
    if syncbound {
        (*cl).time = boundd(old, (*cl).time, new);
    }
    // in listen games the server can be slower than the client
    if new <= old {
        (*cl).time = new;
        return 1.0;
    }
    boundf(0.0, (((*cl).time - old) / (new - old)) as f32, 1.0 + lerpexcess)
}

/// CL_LerpPlayer: the values that belong to the view, `frac` between the last two messages
///
/// # Safety
/// `cl` is the client's state.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_lerp_player(cl: *mut client_state_t, frac: f32, demoplayback: bool) {
    let cl = &mut *cl;
    let mix = |v: &[[f32; 3]; 2]| core::array::from_fn(|i| v[1][i] + frac * (v[0][i] - v[1][i]));
    cl.viewzoom = cl.mviewzoom[1] + frac * (cl.mviewzoom[0] - cl.mviewzoom[1]);
    cl.punchangle = mix(&cl.mpunchangle);
    cl.punchvector = mix(&cl.mpunchvector);
    cl.velocity = mix(&cl.mvelocity);
    // the view is only from the server in demos and when spectating
    if demoplayback || cl.fixangle[0] {
        for i in 0..3 {
            let mut d = cl.mviewangles[0][i] - cl.mviewangles[1][i];
            if d > 180.0 {
                d -= 360.0;
            } else if d < -180.0 {
                d += 360.0;
            }
            cl.viewangles[i] = cl.mviewangles[1][i] + frac * d;
        }
    }
}
