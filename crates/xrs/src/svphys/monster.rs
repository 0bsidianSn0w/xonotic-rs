// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), bones_was_here, David Knapp (Cloudwalk) and dresk
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_move.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! How monsters walk (sv_move.c): one step at a time, not over ledges, and towards an enemy.

use super::edict::{global, prog, Ed};
use super::engine::*;
use super::link::link_and_touch;
use super::math::{add, anglemod, int, normal, to_v3, V3};
use super::trace::{masks_of, point_supercontents, trace_box, trace_line};
use super::*;
use crate::particles::verts::sin_cos;

/// the four corners of a box, y first
fn corners(mins: V3, maxs: V3) -> [[f32; 2]; 4] {
    [[mins[0], mins[1]], [mins[0], maxs[1]], [maxs[0], mins[1]], [maxs[0], maxs[1]]]
}

/// SV_CheckBottom: false if a part of the entity's bottom is over an edge that isn't a staircase
pub unsafe fn check_bottom(ent: Ed) -> bool {
    let mins = add(*ent.origin(), *ent.mins());
    let maxs = add(*ent.origin(), *ent.maxs());
    // mostly it is solid under all corners
    let solid = |[x, y]: [f32; 2]| point_supercontents([x, y, mins[2] - 1.0]) & (SUPERCONTENTS_SOLID | SUPERCONTENTS_BODY) != 0;
    if corners(mins, maxs).into_iter().all(solid) {
        return true;
    }

    let step = sv_stepheight.value;
    let low = mins[2] - 2.0 * step;
    let down = |[x, y]: [f32; 2]| trace_line([x, y, mins[2]], [x, y, low], MOVE_NOMONSTERS, ent, masks_of(ent), extendmovelength());
    let middle = down([((mins[0] + maxs[0]) as f64 * 0.5) as f32, ((mins[1] + maxs[1]) as f64 * 0.5) as f32]);
    if middle.fraction == 1.0 {
        return false;
    }
    // the corners must not be more than a step below the middle
    let mid = middle.endpos[2] as f32;
    corners(mins, maxs).into_iter().all(|corner| {
        let trace = down(corner);
        !(trace.fraction == 1.0 || mid as f64 - trace.endpos[2] > sv_stepheight.value as f64)
    })
}

/// SV_movestep: moves a monster, also up and down a step. If that doesn't work it stays where it is, and this returns
/// false.
pub unsafe fn move_step(ent: Ed, by: V3, relink: bool, noenemy: bool) -> bool {
    if ent.int_flags() & (FL_SWIM | FL_FLY) != 0 {
        return fly_step(ent, by, relink, noenemy);
    }
    let old = *ent.origin();
    let (mins, maxs) = (*ent.mins(), *ent.maxs());
    let step = sv_stepheight.value;
    let run = |start: V3, end: V3| trace_box(start, mins, maxs, end, MOVE_NORMAL, ent, masks_of(ent), extendmovelength());

    // down from a step above the new place
    let mut start = add(old, by);
    start[2] += step;
    let end = [start[0], start[1], start[2] - step * 2.0];
    let mut trace = run(start, end);
    if trace.startsolid {
        start[2] -= step;
        trace = run(start, end);
        if trace.startsolid {
            return false;
        }
    }
    if trace.fraction == 1.0 {
        // over an edge; but if the ground was pulled out, go on and fall
        if ent.int_flags() & FL_PARTIALGROUND == 0 {
            return false;
        }
        *ent.origin() = add(*ent.origin(), by);
        if relink {
            link_and_touch(ent);
        }
        set_onground(ent, false);
        return true;
    }

    *ent.origin() = to_v3(trace.endpos);
    if !check_bottom(ent) {
        if ent.int_flags() & FL_PARTIALGROUND == 0 {
            *ent.origin() = old;
            return false;
        }
        // most of the floor was pulled out, and it tries to get away
        if relink {
            link_and_touch(ent);
        }
        return true;
    }
    let flags = ent.int_flags();
    if flags & FL_PARTIALGROUND != 0 {
        *ent.flags() = (flags & !FL_PARTIALGROUND) as f32;
    }
    if ent.int_flags() & (FL_SWIM | FL_FLY) == 0 && sv_gameplayfix_nostepmoveonsteepslopes.integer != 0 && normal(&trace)[2] < 0.5 {
        *ent.origin() = old;
        return false;
    }
    *ent.groundentity() = Ed(trace.ent.cast()).num();
    if relink {
        link_and_touch(ent);
    }
    true
}

/// what flies and swims doesn't step up
unsafe fn fly_step(ent: Ed, by: V3, relink: bool, noenemy: bool) -> bool {
    let (mins, maxs) = (*ent.mins(), *ent.maxs());
    // first also up or down towards the enemy's height, then only the move
    for vertical in [true, false] {
        let mut to = add(*ent.origin(), by);
        let mut enemy = Ed::world();
        if !noenemy {
            enemy = Ed::of(*ent.enemy(), 125);
            if vertical && !enemy.is_world() {
                let dz = (*ent.origin())[2] - (*enemy.origin())[2];
                if dz > 40.0 {
                    to[2] -= 8.0;
                }
                if dz < 30.0 {
                    to[2] += 8.0;
                }
            }
        }
        let trace = trace_box(*ent.origin(), mins, maxs, to, MOVE_NORMAL, ent, masks_of(ent), extendmovelength());
        if trace.fraction == 1.0 {
            let end = to_v3(trace.endpos);
            if ent.int_flags() & FL_SWIM != 0 && point_supercontents(end) & SUPERCONTENTS_LIQUIDSMASK == 0 {
                // it would leave the water
                return false;
            }
            *ent.origin() = end;
            if relink {
                link_and_touch(ent);
            }
            return true;
        }
        if enemy.is_world() {
            break;
        }
    }
    false
}

/// SV_StepDirection: turns to a direction, and walks if it looks there
unsafe fn step_direction(ent: Ed, yaw: f32, dist: f32) -> bool {
    *ent.ideal_yaw() = yaw;
    VM_changeyaw(prog());

    let yaw = (yaw as f64 * core::f64::consts::PI * 2.0 / 360.0) as f32;
    let (sin, cos) = sin_cos(yaw as f64);
    let by = [(cos * dist as f64) as f32, (sin * dist as f64) as f32, 0.0];
    let old = *ent.origin();
    let moved = move_step(ent, by, false, false);
    if moved {
        let delta = (*ent.angles())[1] - *ent.ideal_yaw();
        if delta > 45.0 && delta < 315.0 {
            // it must turn first
            *ent.origin() = old;
        }
    }
    link_and_touch(ent);
    moved
}

const NO_DIRECTION: f32 = -1.0;

/// SV_NewChaseDir: tries directions until one works, first those towards the enemy
unsafe fn new_chase_dir(actor: Ed, enemy: Ed, dist: f32) {
    let old = anglemod(int(*actor.ideal_yaw() / 45.0).wrapping_mul(45) as f64);
    let back = anglemod((old - 180.0) as f64);
    let try_dir = |dir: f32| dir != back && step_direction(actor, dir, dist);

    let deltax = (*enemy.origin())[0] - (*actor.origin())[0];
    let deltay = (*enemy.origin())[1] - (*actor.origin())[1];
    let toward = |delta: f32, positive: f32, negative: f32| {
        if delta > 10.0 {
            positive
        } else if delta < -10.0 {
            negative
        } else {
            NO_DIRECTION
        }
    };
    let mut first = toward(deltax, 0.0, 180.0);
    let mut second = toward(deltay, 90.0, 270.0);

    if first != NO_DIRECTION && second != NO_DIRECTION {
        let diagonal = match (first == 0.0, second == 90.0) {
            (true, true) => 45.0,
            (true, false) => 315.0,
            (false, true) => 135.0,
            // (not 225, as in Quake)
            (false, false) => 215.0,
        };
        if try_dir(diagonal) {
            return;
        }
    }
    if rand() & 1 != 0 || deltay.abs() > deltax.abs() {
        core::mem::swap(&mut first, &mut second);
    }
    for dir in [first, second] {
        if dir != NO_DIRECTION && try_dir(dir) {
            return;
        }
    }

    // no direct way: as before, then any, and back only if nothing else works
    if old != NO_DIRECTION && step_direction(actor, old, dist) {
        return;
    }
    let upwards = rand() & 1 != 0;
    for i in 0..8 {
        if try_dir((if upwards { i } else { 7 - i }) as f32 * 45.0) {
            return;
        }
    }
    if back != NO_DIRECTION && step_direction(actor, back, dist) {
        return;
    }
    *actor.ideal_yaw() = old;

    // if a bridge was pulled out from under it, it may have no valid place to stand at all (SV_FixCheckBottom)
    if !check_bottom(actor) {
        *actor.flags() = (actor.int_flags() | FL_PARTIALGROUND) as f32;
    }
}

/// SV_CloseEnough
unsafe fn close_enough(ent: Ed, goal: Ed, dist: f32) -> bool {
    let (e, g) = (ent.private(), goal.private());
    (0..3).all(|i| !((*g).areamins[i] > (*e).areamaxs[i] + dist || (*g).areamaxs[i] < (*e).areamins[i] - dist))
}

/// VM_SV_MoveToGoal without the check of the parameter count
///
/// # Safety
/// As the C: called by QuakeC
#[no_mangle]
pub unsafe extern "C" fn xrs_sv_movetogoal() {
    let ent = Ed::of(*global::self_(), 409);
    let goal = Ed::of(*ent.goalentity(), 410);
    let dist = *global::at::<f32>(global::PARM0);
    if ent.int_flags() & (FL_ONGROUND | FL_FLY | FL_SWIM) == 0 {
        *global::at::<f32>(global::RETURN) = 0.0;
        return;
    }
    // the next step would hit the enemy
    if !Ed::of(*ent.enemy(), 420).is_world() && close_enough(ent, goal, dist) {
        return;
    }
    if rand() & 3 == 1 || !step_direction(ent, *ent.ideal_yaw(), dist) {
        new_chase_dir(ent, goal, dist);
    }
}

/// # Safety
/// As the C: an edict of the server
#[no_mangle]
pub unsafe extern "C" fn xrs_sv_checkbottom(ent: Ed) -> bool {
    check_bottom(ent)
}

/// # Safety
/// As the C: an edict of the server, a vector of 3 floats
#[no_mangle]
pub unsafe extern "C" fn xrs_sv_movestep(ent: Ed, by: *const f32, relink: bool, noenemy: bool) -> bool {
    move_step(ent, *by.cast(), relink, noenemy)
}
