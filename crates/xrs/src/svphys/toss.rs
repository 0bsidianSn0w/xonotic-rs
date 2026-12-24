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

//! Missiles, items and gibs: MOVETYPE_TOSS, BOUNCE, BOUNCEMISSILE, FLYMISSILE, FLY and FLY_WORLDONLY.

use super::edict::Ed;
use super::engine::*;
use super::flymove::MAX_CLIP_PLANES;
use super::math::{dot, int, ma_double, min, normal, overlap, scale};
use super::push::push_entity;
use super::velocity::{check_velocity, clip, gravity, or, own_gravity};
use super::water::check_water_transition;
use super::*;
use crate::sys::trace_t;

/// SV_Physics_Toss
pub unsafe fn physics_toss(ent: Ed) {
    if ent.on_ground() && rests(ent) {
        return;
    }
    (*ent.private()).suspendedinairflag = 0;
    check_velocity(ent);
    if *ent.movetype() == MOVETYPE_TOSS as f32 || *ent.movetype() == MOVETYPE_BOUNCE as f32 {
        (*ent.velocity())[2] -= gravity(ent);
    }
    *ent.angles() = ma_double(*ent.angles(), frametime(), *ent.avelocity());

    let mut movetime = frametime() as f32;
    for _ in 0..MAX_CLIP_PLANES {
        // (a NaN ends this too)
        if !matches!(movetime.partial_cmp(&0.0), Some(core::cmp::Ordering::Greater)) {
            break;
        }
        // The buzzsaws in r2m6 and r2m7 use MOVETYPE_FLY and rely on moving while they are stuck in the world.
        let checkstuck = *ent.movetype() != MOVETYPE_FLY as f32;
        let pushed = push_entity(ent, scale(*ent.velocity(), movetime), true, checkstuck);
        if pushed.teleported || ent.free() {
            return;
        }
        let trace = pushed.trace;
        if trace.fraction == 1.0 {
            break;
        }
        movetime = (movetime as f64 * (1.0 - min(1.0, trace.fraction))) as f32;
        if hit(ent, &trace) || sv_gameplayfix_slidemoveprojectiles.integer == 0 {
            movetime = 0.0;
        }
    }
    check_water_transition(ent);
}

/// whether an entity that is on the ground stays as it is
unsafe fn rests(ent: Ed) -> bool {
    let ground = Ed::of(*ent.groundentity(), 2566);
    if (*ent.velocity())[2] >= 1.0 / 32.0 && sv_gameplayfix_upwardvelocityclearsongroundflag.integer != 0 {
        // on its way up
        *ent.flags() -= FL_ONGROUND as f32;
        return false;
    }
    // the world never moves
    if *ent.groundentity() == 0 || sv_gameplayfix_noairborncorpse.integer == 0 {
        return true;
    }
    if (*ent.private()).suspendedinairflag != 0 && ground.free() {
        // the bmodel it was on is gone: it stays in the air
        *ent.groundentity() = 0;
        return sv_gameplayfix_noairborncorpse_allowsuspendeditems.integer != 0;
    }
    let (a, b) = (ent.private(), ground.private());
    overlap((*a).cullmins, (*a).cullmaxs, (*b).cullmins, (*b).cullmaxs)
}

/// changes the velocity after a hit; returns whether the entity stops there
unsafe fn hit(ent: Ed, trace: &trace_t) -> bool {
    let plane = normal(trace);
    let velocity = *ent.velocity();
    let floor = plane[2] as f64 > 0.7;
    let stops = match int(*ent.movetype()) {
        MOVETYPE_BOUNCEMISSILE => {
            *ent.velocity() = clip(velocity, plane, 1.0 + or(*ent.bouncefactor(), 1.0));
            false
        }
        MOVETYPE_BOUNCE => {
            let bouncestop = or(*ent.bouncestop(), 60.0 / 800.0);
            *ent.velocity() = clip(velocity, plane, 1.0 + or(*ent.bouncefactor(), 0.5));
            let speed = if sv_gameplayfix_grenadebouncedownslopes.integer != 0 { dot(plane, *ent.velocity()).abs() } else { (*ent.velocity())[2] };
            floor && speed < sv_gravity.value * bouncestop * own_gravity(ent)
        }
        _ => {
            *ent.velocity() = clip(velocity, plane, 1.0);
            let ground = Ed(trace.ent.cast());
            // (the C reads the solid of NULL if there is none, which takes a fraction that is a NaN)
            if floor && !ground.0.is_null() && *ground.solid() == SOLID_BSP as f32 {
                (*ent.private()).suspendedinairflag = 1;
            }
            floor
        }
    };
    set_onground(ent, stops);
    if stops {
        *ent.groundentity() = Ed(trace.ent.cast()).num();
        *ent.velocity() = [0.0; 3];
        *ent.avelocity() = [0.0; 3];
    }
    stops
}
