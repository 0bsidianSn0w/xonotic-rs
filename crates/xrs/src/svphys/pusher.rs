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

//! Doors, lifts and trains (MOVETYPE_PUSH): they move through everything, and what is in the way is pushed.

use super::edict::{execute, global, model_by_index, Ed};
use super::engine::*;
use super::link::{entities_in_box, link, link_and_touch};
use super::math::{add, angle_vectors, dot, int, ma, neg, nonzero, scale, sub, wrap_degrees, V3};
use super::push::{nudge_from_pivot, push_entity};
use super::trace::{clip_box, masks_of, Masks, Placed};
use super::*;
use crate::matrix::Matrix4x4;
use crate::sys::{model_t, trace_t};
use core::mem::MaybeUninit;

/// SV_Physics_Pusher: moves until it is time to think, then thinks
pub unsafe fn physics_pusher(ent: Ed) {
    let oldltime = *ent.ltime();
    let thinktime = *ent.nextthink();
    let movetime = if (thinktime as f64) < *ent.ltime() as f64 + frametime() {
        let left = thinktime - *ent.ltime();
        if left < 0.0 { 0.0 } else { left }
    } else {
        frametime() as f32
    };
    if movetime != 0.0 {
        // ltime advances if it isn't blocked
        push_move(ent, movetime);
    }
    if thinktime > oldltime && thinktime <= *ent.ltime() {
        *ent.nextthink() = 0.0;
        *global::time() = time() as f32;
        *global::self_() = ent.num();
        *global::other() = Ed::world().num();
        execute(*ent.think(), c"QC function self.think is missing");
    }
}

/// moves and turns the pusher itself
unsafe fn advance(pusher: Ed, movetime: f32) {
    *pusher.origin() = ma(*pusher.origin(), movetime, *pusher.velocity());
    *pusher.angles() = ma(*pusher.angles(), movetime, *pusher.avelocity());
}

unsafe fn wrap_angles(pusher: Ed) {
    *pusher.angles() = (*pusher.angles()).map(wrap_degrees);
}

/// the box a pusher moves through; `turn` is what is added to its angles
unsafe fn swept_box(model: &model_t, origin: V3, step: V3, turn: V3) -> (V3, V3) {
    let (low, high) = if turn[0] != 0.0 || turn[2] != 0.0 {
        (model.rotatedmins, model.rotatedmaxs)
    } else if turn[1] != 0.0 {
        (model.yawmins, model.yawmaxs)
    } else {
        (model.normalmins, model.normalmaxs)
    };
    let (mut mins, mut maxs) = ([0.0; 3], [0.0; 3]);
    for i in 0..3 {
        if step[i] > 0.0 {
            mins[i] = low[i] + origin[i] - 1.0;
            maxs[i] = high[i] + step[i] + origin[i] + 1.0;
        } else {
            mins[i] = low[i] + step[i] + origin[i] - 1.0;
            maxs[i] = high[i] + origin[i] + 1.0;
        }
    }
    (mins, maxs)
}

static mut IN_THE_WAY: EdictList = NO_EDICTS;
/// numbers of the entities that were pushed, to put them back
static mut MOVED: [u16; MAX_EDICTS] = [0; MAX_EDICTS];

/// a pusher that has moved to where it wants to be
struct Pusher {
    ent: Ed,
    /// where it was
    origin: V3,
    angles: V3,
    ltime: f32,
    /// its solid, which is SOLID_NOT while something is pushed
    solid: f32,
    /// what it does in this frame
    step: V3,
    turn: V3,
    rotated: bool,
    at: Placed,
}

/// SV_PushMove
unsafe fn push_move(pusher: Ed, movetime: f32) {
    if !nonzero(*pusher.velocity()) && !nonzero(*pusher.avelocity()) {
        *pusher.ltime() += movetime;
        return;
    }
    match int(*pusher.solid()) {
        SOLID_BSP | SOLID_BBOX | SOLID_SLIDEBOX | SOLID_CORPSE => {}
        SOLID_NOT | SOLID_TRIGGER => {
            advance(pusher, movetime);
            wrap_angles(pusher);
            *pusher.ltime() += movetime;
            return link(pusher);
        }
        _ => {
            Con_Printf(c"SV_PushMove: entity #%i, unrecognized solid type %f\n".as_ptr(), pusher.num(), *pusher.solid() as f64);
            return;
        }
    }
    let index = int(*pusher.modelindex());
    let model = model_by_index(index);
    // (without a model the C crashes)
    if !(1..MAX_MODELS).contains(&index) || model.is_null() {
        Con_Printf(c"SV_PushMove: entity #%i has an invalid modelindex %f\n".as_ptr(), pusher.num(), *pusher.modelindex() as f64);
        return;
    }
    let owner = *pusher.owner();
    let rotated = dot(*pusher.angles(), *pusher.angles()) + dot(*pusher.avelocity(), *pusher.avelocity()) > 0.0;
    let step = scale(*pusher.velocity(), movetime);
    let turn = scale(*pusher.avelocity(), movetime);
    let (mins, maxs) = swept_box(&*model, *pusher.origin(), step, turn);
    let (origin, angles, ltime) = (*pusher.origin(), *pusher.angles(), *pusher.ltime());

    advance(pusher, movetime);
    *pusher.ltime() += movetime;
    link(pusher);

    // Tenebrae's MOVETYPE_FAKEPUSH doesn't push
    let list = &raw mut IN_THE_WAY;
    let n = if *pusher.movetype() == MOVETYPE_FAKEPUSH as f32 { 0 } else { entities_in_box(mins, maxs, list) };
    if n > 0 {
        let at = Placed::new(pusher.model(), Matrix4x4::from_quake_entity(*pusher.origin(), *pusher.angles(), 1.0));
        let p = Pusher { ent: pusher, origin, angles, ltime, solid: *pusher.solid(), step, turn, rotated, at };
        p.push_all(owner, list, n);
    }
    wrap_angles(pusher);
}

impl Pusher {
    /// pushes everything in the list, until something blocks
    unsafe fn push_all(&self, owner: i32, list: *const EdictList, n: usize) {
        // only needed for what is pushed by a rotating one
        let axes = if self.rotated { Some(angle_vectors(neg(self.turn))) } else { None };
        let num = self.ent.num();
        let mut moved = 0;
        for i in 0..n {
            let check = (*list)[i];
            let movetype = int(*check.movetype());
            if matches!(movetype, MOVETYPE_NONE | MOVETYPE_PUSH | MOVETYPE_FOLLOW | MOVETYPE_NOCLIP | MOVETYPE_FLY_WORLDONLY) {
                continue;
            }
            if *check.owner() == num || owner == check.num() {
                continue;
            }
            // MOVETYPE_STEP may have to check for water transitions
            (*check.private()).waterposition_forceupdate = true;
            let masks = masks_of(check);

            // what stands on the pusher is moved, and what is in its new place
            let rides = check.on_ground() && Ed::of(*check.groundentity(), 1763) == self.ent;
            if !rides && !self.contains(check, masks) {
                continue;
            }

            let pivot = self.pivot(check);
            let push = match &axes {
                Some(axes) => {
                    let org = add(sub(*check.origin(), *self.ent.origin()), pivot);
                    let turned = [dot(org, axes.forward), dot(org, axes.left), dot(org, axes.up)];
                    add(sub(turned, org), self.step)
                }
                None => self.step,
            };
            (*check.private()).moved_from = *check.origin();
            (*check.private()).moved_fromangles = *check.angles();
            MOVED[moved] = check.num() as u16;
            moved += 1;

            if movetype == MOVETYPE_PHYSICS {
                // these have better collisions of their own
                *check.origin() = add(*check.origin(), push);
                link_and_touch(check);
                continue;
            }
            if self.push(check, push) || !self.contains(check, masks) {
                continue;
            }
            // still inside
            if nudge_from_pivot(check, pivot) {
                // for the triggers there
                push_entity(check, [0.0; 3], true, true);
                continue;
            }
            if (*check.mins())[0] == (*check.maxs())[0] {
                continue;
            }
            if *check.solid() == SOLID_NOT as f32 || *check.solid() == SOLID_TRIGGER as f32 {
                squash(check);
                continue;
            }
            self.move_back(moved);
            self.blocked_by(check);
            break;
        }
    }

    /// the middle of an entity's box, VectorLerp(mins, 0.5f, maxs)
    unsafe fn pivot(&self, check: Ed) -> V3 {
        let (mins, maxs) = (*check.mins(), *check.maxs());
        ma(mins, 0.5, sub(maxs, mins))
    }

    /// whether an entity is in the pusher
    unsafe fn contains(&self, check: Ed, masks: Masks) -> bool {
        let mut t = MaybeUninit::<trace_t>::uninit();
        let origin = *check.origin();
        clip_box(t.as_mut_ptr(), self.ent, &self.at, SUPERCONTENTS_BODY, origin, *check.mins(), *check.maxs(), origin, masks, extendmovelength());
        (*t.as_ptr()).startsolid
    }

    /// moves an entity out of the way; returns whether a touch function moved it somewhere else
    unsafe fn push(&self, check: Ed, push: V3) -> bool {
        *self.ent.solid() = SOLID_NOT as f32;
        let pushed = push_entity(check, push, true, true);
        let fraction = pushed.trace.fraction;
        let yaw = &raw mut (*check.angles())[1];
        *yaw = (*yaw as f64 + fraction * self.turn[1] as f64) as f32;
        *self.ent.solid() = self.solid;
        if pushed.teleported {
            return true;
        }
        // things fall off if they go through or under a wall, or over a ledge
        if *check.movetype() != MOVETYPE_WALK as f32 && (fraction < 1.0 || Ed::of(*check.groundentity(), 1828) != self.ent) {
            set_onground(check, false);
        }
        false
    }

    /// the pusher and what it has moved go back to where they were
    unsafe fn move_back(&self, moved: usize) {
        *self.ent.origin() = self.origin;
        *self.ent.angles() = self.angles;
        *self.ent.ltime() = self.ltime;
        link(self.ent);
        for i in 0..moved {
            let ed = Ed::of(MOVED[i] as i32, 1880);
            *ed.origin() = (*ed.private()).moved_from;
            *ed.angles() = (*ed.private()).moved_fromangles;
            link(ed);
        }
    }

    /// without a blocked function it waits until the obstacle is gone
    unsafe fn blocked_by(&self, check: Ed) {
        if *self.ent.blocked() != 0 {
            *global::time() = time() as f32;
            *global::self_() = self.ent.num();
            *global::other() = check.num();
            execute(*self.ent.blocked(), c"QC function self.blocked is missing");
        }
    }
}

/// a corpse or trigger gets a flat box, so nothing can touch it anymore, unless sv_gameplayfix_nosquashentities is set
unsafe fn squash(check: Ed) {
    if sv_gameplayfix_nosquashentities.integer == 0 {
        (*check.mins())[0] = 0.0;
        (*check.mins())[1] = 0.0;
        *check.maxs() = *check.mins();
    }
}
