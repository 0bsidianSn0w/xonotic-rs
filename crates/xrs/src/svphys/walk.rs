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

//! How players move (MOVETYPE_WALK, and the flying movetypes of clients).

use super::edict::Ed;
use super::engine::*;
use super::flymove::{fly_move, FLOOR, TELEPORTED, WALL};
use super::link::link_and_touch;
use super::math::{angle_vectors, dot, normal, scale, sub, V3};
use super::push::push_entity;
use super::trace::{masks_of, trace_box};
use super::velocity::check_velocity;
use super::water::check_water;
use super::*;

/// what a move changes, to go back to it
struct State {
    origin: V3,
    velocity: V3,
    flags: i32,
    groundentity: i32,
}

impl State {
    unsafe fn save(ent: Ed) -> State {
        State { origin: *ent.origin(), velocity: *ent.velocity(), flags: ent.int_flags(), groundentity: *ent.groundentity() }
    }
    unsafe fn restore(&self, ent: Ed) {
        *ent.origin() = self.origin;
        *ent.velocity() = self.velocity;
        *ent.flags() = self.flags as f32;
        *ent.groundentity() = self.groundentity;
    }
}

/// a horizontal distance that counts as not moving
const STILL: f64 = 0.03125;

/// SV_WalkMove: slides along what is hit; if that is a step, tries again from above it; and goes down steps
pub unsafe fn walk_move(ent: Ed) {
    // the client sent the same time twice
    if frametime() <= 0.0 {
        return;
    }
    let applygravity = !check_water(ent) && *ent.movetype() == MOVETYPE_WALK as f32 && ent.int_flags() & FL_WATERJUMP == 0;
    check_velocity(ent);

    let oldonground = ent.on_ground();
    let (start_origin, start_velocity) = (*ent.origin(), *ent.velocity());
    let stepheight = if sv_gameplayfix_stepmultipletimes.integer != 0 { sv_stepheight.value } else { 0.0 };
    let mut clip = fly_move(ent, frametime() as f32, applygravity, None, stepheight);
    if sv_gameplayfix_downtracesupportsongroundflag.integer != 0 && clip & FLOOR == 0 && finds_floor(ent) {
        clip |= FLOOR;
    }
    if clip & FLOOR == 0 {
        set_onground(ent, false);
    }
    check_velocity(ent);
    link_and_touch(ent);
    if clip & TELEPORTED != 0 || ent.int_flags() & FL_WATERJUMP != 0 || sv_nostep.integer != 0 {
        return;
    }

    let original = State::save(ent);
    if clip & WALL != 0 {
        if !wants_up(ent, start_velocity, oldonground) || !step_up(ent, start_origin, start_velocity, applygravity, &original) {
            return;
        }
    } else if sv_gameplayfix_stepdown.integer == 0
        || *ent.waterlevel() >= 3.0
        || start_velocity[2] as f64 >= 1.0 / 32.0
        || !oldonground
        || ent.on_ground()
    {
        return;
    }

    // down
    let down = (-sv_stepheight.value as f64 + start_velocity[2] as f64 * frametime()) as f32;
    let pushed = push_entity(ent, [0.0, 0.0, down], true, true);
    if pushed.teleported {
        return;
    }
    // Landing on a good floor doesn't set ONGROUND: one could jump while stepping up in a jump (Quake2's double jump).
    // On anything else, which happens near walls and slopes, the move without the step counts, or players could hop up
    // slopes that are too steep.
    if !(pushed.trace.fraction < 1.0 && normal(&pushed.trace)[2] as f64 > 0.7) {
        original.restore(ent);
    }
    check_velocity(ent);
    link_and_touch(ent);
}

/// looks for a floor just below; if there is one it becomes the ground entity, so that movers carry the player
unsafe fn finds_floor(ent: Ed) -> bool {
    let [x, y, z] = *ent.origin();
    let (movetype, solid) = (*ent.movetype(), *ent.solid());
    // (not trace_kind: this compares the floats)
    let kind = if movetype == MOVETYPE_FLYMISSILE as f32 {
        MOVE_MISSILE
    } else if movetype == MOVETYPE_FLY_WORLDONLY as f32 {
        MOVE_WORLDONLY
    } else if solid == SOLID_TRIGGER as f32 || solid == SOLID_NOT as f32 {
        MOVE_NOMONSTERS
    } else {
        MOVE_NORMAL
    };
    let trace = trace_box([x, y, z + 1.0], *ent.mins(), *ent.maxs(), [x, y, z - 1.0], kind, ent, masks_of(ent), extendmovelength());
    let found = trace.fraction < 1.0 && normal(&trace)[2] as f64 > 0.7;
    if found {
        *ent.groundentity() = Ed(trace.ent.cast()).num();
    }
    found
}

/// whether to try to get up what blocked the move
unsafe fn wants_up(ent: Ed, start_velocity: V3, oldonground: bool) -> bool {
    // not moving into the step
    if (start_velocity[0].abs() as f64) < STILL && (start_velocity[1].abs() as f64) < STILL {
        return false;
    }
    if *ent.movetype() != MOVETYPE_FLY as f32 {
        // gibbed by a trigger
        if *ent.movetype() != MOVETYPE_WALK as f32 {
            return false;
        }
        // in a jump, unless sv_jumpstep
        if sv_jumpstep.integer == 0 && !oldonground && *ent.waterlevel() == 0.0 {
            return false;
        }
    }
    true
}

/// moves up and then forward from where the move started; returns whether to go on with moving down
unsafe fn step_up(ent: Ed, start_origin: V3, start_velocity: V3, applygravity: bool, original: &State) -> bool {
    *ent.origin() = start_origin;
    *ent.velocity() = start_velocity;
    if push_entity(ent, [0.0, 0.0, sv_stepheight.value], true, true).teleported {
        return false;
    }

    (*ent.velocity())[2] = 0.0;
    // (fly_move doesn't set this when it returns 7 without a wall or 3; the C then reads what is on the stack)
    let mut stepnormal = [0.0; 3];
    let clip = fly_move(ent, frametime() as f32, applygravity, Some(&mut stepnormal), 0.0);
    (*ent.velocity())[2] += start_velocity[2];
    if clip & TELEPORTED != 0 {
        return false;
    }
    check_velocity(ent);
    link_and_touch(ent);

    // no progress, possibly because of the precision of the clipping hulls
    let still = |axis: usize| ((original.origin[axis] - (*ent.origin())[axis]).abs() as f64) < STILL;
    if clip != 0 && still(1) && still(0) {
        original.restore(ent);
        return false;
    }
    if clip & WALL != 0 && sv_wallfriction.integer != 0 {
        wall_friction(ent, stepnormal);
    }
    true
}

/// SV_WallFriction: slower along a wall one looks at
unsafe fn wall_friction(ent: Ed, stepnormal: V3) {
    let forward = angle_vectors(*ent.v_angle()).forward;
    let d = (dot(stepnormal, forward) as f64 + 0.5) as f32;
    if d < 0.0 {
        let velocity = *ent.velocity();
        let side = sub(velocity, scale(stepnormal, dot(stepnormal, velocity)));
        (*ent.velocity())[0] = side[0] * (1.0 + d);
        (*ent.velocity())[1] = side[1] * (1.0 + d);
    }
}
