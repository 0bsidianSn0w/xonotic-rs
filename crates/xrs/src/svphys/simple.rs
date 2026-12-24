// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), bones_was_here, David Knapp (Cloudwalk) and dresk
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_phys.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The simple movetypes: FOLLOW (attached to another entity), NOCLIP and STEP (monsters).

use super::edict::{execute, global, Ed};
use super::engine::*;
use super::flymove::fly_move;
use super::link::{link, link_and_touch};
use super::math::{add, angle_vectors, dot, ma_double, same, V3};
use super::velocity::check_velocity;
use super::water::check_water_transition;
use super::*;

/// SV_Physics_Follow: view_ofs is the offset, punchangle the angles of the other one when it was attached, v_angle the
/// difference in angles
pub unsafe fn physics_follow(ent: Ed) {
    let e = Ed::of(*ent.aiment(), 2434);
    let ofs = *ent.view_ofs();
    if same(*e.angles(), *ent.punchangle()) {
        *ent.origin() = add(*e.origin(), ofs);
    } else {
        let axes = |a: V3| angle_vectors([-a[0], a[1], a[2]]);
        let old = axes(*ent.punchangle());
        let v: V3 = core::array::from_fn(|i| ofs[0] * old.forward[i] + ofs[1] * old.right[i] + ofs[2] * old.up[i]);
        let new = axes(*e.angles());
        *ent.origin() = add([dot(v, new.forward), dot(v, new.right), dot(v, new.up)], *e.origin());
    }
    *ent.angles() = add(*e.angles(), *ent.v_angle());
    link(ent);
}

/// MOVETYPE_NOCLIP: through everything
pub unsafe fn noclip(ent: Ed) {
    *ent.origin() = ma_double(*ent.origin(), frametime(), *ent.velocity());
    *ent.angles() = ma_double(*ent.angles(), frametime(), *ent.avelocity());
}

/// SV_Physics_Step: monsters fall if they aren't on the ground, QuakeC moves them otherwise. Also for things that lie
/// still, but fall if the floor is pulled out from under them.
pub unsafe fn physics_step(ent: Ed) {
    let flags = ent.int_flags();
    let impact_velocity = *ent.velocity();
    if flags & (FL_FLY | FL_SWIM) != 0 {
        return;
    }
    if flags & FL_ONGROUND != 0 {
        if impact_velocity[2] >= 1.0 / 32.0 && sv_gameplayfix_upwardvelocityclearsongroundflag.integer != 0 {
            *ent.flags() -= FL_ONGROUND as f32;
            fall(ent);
            (*ent.private()).waterposition_forceupdate = true;
        }
        return;
    }
    let hitsound = (impact_velocity[2] as f64) < sv_gravity.value as f64 * -0.1;
    fall(ent);
    if hitsound && ent.on_ground() {
        landed(ent, impact_velocity);
    }
    (*ent.private()).waterposition_forceupdate = true;
}

unsafe fn fall(ent: Ed) {
    check_velocity(ent);
    fly_move(ent, frametime() as f32, true, None, 0.0);
    link_and_touch(ent);
}

/// tells QuakeC, or plays the sound
unsafe fn landed(ent: Ed, velocity: V3) {
    if *ent.movetypesteplandevent() != 0 {
        *global::at::<V3>(global::PARM0) = velocity;
        *global::self_() = ent.num();
        *global::time() = time() as f32;
        execute(*ent.movetypesteplandevent(), c"movetypesteplandevent: NULL function");
    } else if !sv_sound_land.string.is_null() {
        SV_StartSound(ent, 0, sv_sound_land.string, 255, 1.0, false, 1.0);
    }
}

/// MOVETYPE_STEP after thinking: checks for water if the entity has moved
pub unsafe fn step_water(ent: Ed) {
    let p = ent.private();
    if (*p).waterposition_forceupdate || !same(*ent.origin(), (*p).waterposition_origin) {
        (*p).waterposition_forceupdate = false;
        (*p).waterposition_origin = *ent.origin();
        check_water_transition(ent);
    }
}
