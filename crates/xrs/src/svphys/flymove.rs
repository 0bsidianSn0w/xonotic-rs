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

//! Moving with sliding along the planes that are hit.

use super::edict::Ed;
use super::engine::*;
use super::math::{cross, dot, nonzero, normal, normalize, scale, V3};
use super::push::push_entity;
use super::think::impact;
use super::velocity::{clip, gravity};
use super::*;

// what fly_move returns
/// hit a floor
pub const FLOOR: u32 = 1;
/// hit a wall or step
pub const WALL: u32 = 2;
/// a touch function has moved the entity somewhere else
pub const TELEPORTED: u32 = 8;

pub const MAX_CLIP_PLANES: usize = 5;

/// what the loop over the hits ends with
enum End {
    /// the rest of the move is as usual
    Blocked(u32),
    /// return this at once
    Return(u32),
}

/// SV_FlyMove: moves by velocity * `movetime` and changes the velocity by what is hit. With a `stepheight` it also goes
/// up steps; without, `stepnormal` gets the normal of a vertical wall. Returns FLOOR etc., 4 is a dead stop.
pub unsafe fn fly_move(ent: Ed, movetime: f32, applygravity: bool, stepnormal: Option<&mut V3>, stepheight: f32) -> u32 {
    if movetime <= 0.0 {
        return 0;
    }
    let restore = *ent.velocity();
    let mut pull = 0.0;
    if applygravity {
        pull = gravity(ent);
        if falls(ent) {
            (*ent.velocity())[2] -= if sv_gameplayfix_gravityunaffectedbyticrate.integer != 0 { pull * 0.5 } else { pull };
        }
    }

    let primal = *ent.velocity();
    let blocked = match slide(ent, movetime, primal, restore, stepnormal, stepheight) {
        End::Return(blocked) => return blocked,
        End::Blocked(blocked) => blocked,
    };

    // from QW: getting out of water is easier
    if sv_gameplayfix_easierwaterjump.integer != 0 && ent.int_flags() & FL_WATERJUMP != 0 && blocked & TELEPORTED == 0 {
        *ent.velocity() = primal;
    }
    // the second half of the gravity
    if applygravity && falls(ent) && sv_gameplayfix_gravityunaffectedbyticrate.integer != 0 {
        (*ent.velocity())[2] -= pull * 0.5;
    }
    blocked
}

#[inline(always)]
unsafe fn falls(ent: Ed) -> bool {
    sv_gameplayfix_nogravityonground.integer == 0 || !ent.on_ground()
}

unsafe fn slide(ent: Ed, movetime: f32, primal: V3, restore: V3, mut stepnormal: Option<&mut V3>, stepheight: f32) -> End {
    let mut blocked = 0;
    let mut original = primal;
    let mut planes = [[0.0; 3]; MAX_CLIP_PLANES];
    let mut numplanes = 0;
    let mut time_left = movetime;
    for _ in 0..MAX_CLIP_PLANES {
        if !nonzero(*ent.velocity()) {
            break;
        }
        let pushed = push_entity(ent, scale(*ent.velocity(), time_left), sv_gameplayfix_impactbeforeonground.integer != 0, true);
        let mut trace = pushed.trace;
        if pushed.teleported {
            blocked |= TELEPORTED;
            break;
        }
        // stuck in the world, and unstick didn't help
        if trace.worldstartsolid && trace.allsolid {
            *ent.velocity() = restore;
            return End::Return(3);
        }
        if trace.fraction == 1.0 {
            break;
        }
        time_left = (time_left as f64 * (1.0 - trace.fraction)) as f32;

        let up = normal(&trace)[2];
        if up != 0.0 {
            if up as f64 > 0.7 {
                blocked |= FLOOR;
                if trace.ent.is_null() {
                    Con_Printf(c"SV_FlyMove: !trace.ent".as_ptr());
                    trace.ent = Ed::world().0.cast();
                }
                set_onground(ent, true);
                *ent.groundentity() = Ed(trace.ent.cast()).num();
            }
        } else if stepheight != 0.0 {
            match step_up(ent, time_left, stepheight) {
                Step::Teleported => {
                    blocked |= TELEPORTED;
                    break;
                }
                Step::Moved(fraction) => {
                    time_left = (time_left as f64 * (1.0 - fraction)) as f32;
                    numplanes = 0;
                    continue;
                }
                Step::Rejected => {}
            }
        } else {
            blocked |= WALL;
            // for the friction of players at walls
            if let Some(n) = &mut stepnormal {
                **n = normal(&trace);
            }
        }

        if sv_gameplayfix_impactbeforeonground.integer == 0 {
            // Unlike other movetypes this one calls the touch functions after setting ONGROUND, which id1's fiends rely on.
            if *ent.solid() >= SOLID_TRIGGER as f32 && !trace.ent.is_null() && !impact(ent, &trace) {
                blocked |= TELEPORTED;
                break;
            }
            if ent.free() {
                return End::Return(blocked);
            }
        }

        if trace.fraction >= 0.001 {
            // got somewhere
            original = *ent.velocity();
            numplanes = 0;
        }
        if numplanes >= MAX_CLIP_PLANES {
            // this shouldn't really happen
            *ent.velocity() = [0.0; 3];
            blocked = 3;
            break;
        }
        planes[numplanes] = normal(&trace);
        numplanes += 1;

        match along_planes(original, &planes[..numplanes]) {
            Some(velocity) => *ent.velocity() = velocity,
            None if numplanes != 2 => {
                *ent.velocity() = [0.0; 3];
                blocked = 7;
                break;
            }
            None => {
                // along the crease; normalized, or falling in corners would be slower
                let dir = normalize(cross(planes[0], planes[1]));
                *ent.velocity() = scale(dir, dot(dir, *ent.velocity()));
            }
        }
        // against the velocity it started with: stop, or it would oscillate in sloping corners
        if dot(*ent.velocity(), primal) <= 0.0 {
            *ent.velocity() = [0.0; 3];
            break;
        }
    }
    End::Blocked(blocked)
}

/// `velocity` along one of the planes, if there is one that keeps it from going into any other
fn along_planes(velocity: V3, planes: &[V3]) -> Option<V3> {
    planes.iter().enumerate().find_map(|(i, plane)| {
        let along = clip(velocity, *plane, 1.0);
        // (going into one, not "not going away": the difference is a NaN)
        let into = planes.iter().enumerate().any(|(j, other)| j != i && dot(along, *other) < 0.0);
        (!into).then_some(along)
    })
}

enum Step {
    Teleported,
    /// the fraction of the forward move
    Moved(f64),
    Rejected,
}

/// up, forward for the rest of the time, and down again
unsafe fn step_up(ent: Ed, time_left: f32, stepheight: f32) -> Step {
    let push = scale(*ent.velocity(), time_left);
    let org = *ent.origin();
    if push_entity(ent, [0.0, 0.0, stepheight], false, true).teleported {
        return Step::Teleported;
    }
    let forward = push_entity(ent, push, false, true);
    if forward.teleported {
        return Step::Teleported;
    }
    if push_entity(ent, [0.0, 0.0, org[2] - (*ent.origin())[2]], false, true).teleported {
        return Step::Teleported;
    }
    // any progress counts
    let origin = *ent.origin();
    if origin[0] - org[0] != 0.0 || origin[1] - org[1] != 0.0 {
        Step::Moved(forward.trace.fraction)
    } else {
        *ent.origin() = org;
        Step::Rejected
    }
}
