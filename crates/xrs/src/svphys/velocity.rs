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

//! Velocities: limits, gravity, and sliding off a plane.

use super::edict::Ed;
use super::engine::*;
use super::math::{dot, ma, scale, V3};

/// SV_CheckVelocity: no NaN in velocity and origin, not faster than sv_maxvelocity
pub unsafe fn check_velocity(ent: Ed) {
    for i in 0..3 {
        if (*ent.velocity())[i].is_nan() {
            Con_Printf(c"Got a NaN velocity on entity #%i (%s)\n".as_ptr(), ent.num(), ent.classname_str());
            (*ent.velocity())[i] = 0.0;
        }
        if (*ent.origin())[i].is_nan() {
            Con_Printf(c"Got a NaN origin on entity #%i (%s)\n".as_ptr(), ent.num(), ent.classname_str());
            (*ent.origin())[i] = 0.0;
        }
    }

    // player_run and player_stand1 of id1 malfunction with a denormalized velocity
    let velocity = ent.velocity();
    if (dot(*velocity, *velocity) as f64) < 0.0000001 {
        *velocity = [0.0; 3];
    }

    let speed2 = dot(*velocity, *velocity);
    let limit = sv_maxvelocity.value;
    if speed2 > limit * limit {
        *velocity = scale(*velocity, (limit as f64 / (speed2 as f64).sqrt()) as f32);
    }
}

/// SV_Gravity: what an entity's velocity loses in this frame
pub unsafe fn gravity(ent: Ed) -> f32 {
    ((own_gravity(ent) * sv_gravity.value) as f64 * frametime()) as f32
}

/// an entity's gravity, 1 if it isn't set
#[inline(always)]
pub unsafe fn own_gravity(ent: Ed) -> f32 {
    or(*ent.gravity(), 1.0)
}

/// `value`, or `default` for 0
#[inline(always)]
pub fn or(value: f32, default: f32) -> f32 {
    if value == 0.0 { default } else { value }
}

/// ClipVelocity: slides off what was hit. An `overbounce` of 1 stops the movement into the plane, more bounces.
#[inline]
pub fn clip(velocity: V3, normal: V3, overbounce: f32) -> V3 {
    const STOP_EPSILON: f64 = 0.1;
    let backoff = -dot(velocity, normal) * overbounce;
    ma(velocity, backoff, normal).map(|v| if v as f64 > -STOP_EPSILON && (v as f64) < STOP_EPSILON { 0.0 } else { v })
}

/// # Safety
/// As the C: an edict of the server
#[no_mangle]
pub unsafe extern "C" fn xrs_sv_checkvelocity(ent: Ed) {
    check_velocity(ent)
}
