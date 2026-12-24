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

//! Moving an entity along a line until it hits something, and getting it out of solid.

use super::edict::{prog, Ed};
use super::engine::*;
use super::link::{link, touch_triggers};
use super::math::{add, dot, int, ma, normal, sub, to_v3, V3};
use super::think::impact;
use super::trace::{masks_of, trace_box};
use super::*;
use crate::sys::trace_t;

/// the MOVE_ type of an entity's traces
#[inline(always)]
pub fn trace_kind(movetype: i32, solid: i32) -> i32 {
    match (movetype, solid) {
        (MOVETYPE_FLYMISSILE, _) => MOVE_MISSILE,
        (MOVETYPE_FLY_WORLDONLY, _) => MOVE_WORLDONLY,
        // only against bmodels
        (_, SOLID_TRIGGER | SOLID_NOT) => MOVE_NOMONSTERS,
        _ => MOVE_NORMAL,
    }
}

/// what push_entity does
pub struct Pushed {
    pub trace: trace_t,
    /// a touch function has moved the entity somewhere else
    pub teleported: bool,
}

/// SV_PushEntity: moves an entity by `push`, or until it hits something. The velocity stays as it is.
/// `dotouch`: runs the touch functions of what it gets into. `checkstuck`: if it starts in solid it is moved out first.
pub unsafe fn push_entity(ent: Ed, push: V3, dotouch: bool, checkstuck: bool) -> Pushed {
    let kind = trace_kind(int(*ent.movetype()), int(*ent.solid()));
    let (mins, maxs) = (*ent.mins(), *ent.maxs());
    let run = || {
        let start = *ent.origin();
        trace_box(start, mins, maxs, add(start, push), kind, ent, masks_of(ent), extendmovelength())
    };
    let mut trace = run();
    if trace.allsolid && checkstuck {
        if unstick(ent) {
            trace = run();
        } else if trace.worldstartsolid {
            // stuck in the world
            return Pushed { trace, teleported: false };
        }
    }

    *ent.origin() = to_v3(trace.endpos);
    *ent.oldorigin() = to_v3(trace.endpos); // for unstick
    link(ent);

    let mut teleported = false;
    if dotouch {
        touch_triggers(ent);
        let hit = Ed(trace.ent.cast());
        if *ent.solid() >= SOLID_TRIGGER as f32 && !hit.0.is_null() && (!ent.on_ground() || *ent.groundentity() != hit.num()) {
            teleported = !impact(ent, &trace);
        }
    }
    Pushed { trace, teleported }
}

// unstickresult_t
const UNSTICK_STUCK: i32 = 0;
const UNSTICK_GOOD: i32 = -1;
const UNSTICK_UNSTUCK: i32 = 1;

/// SV_UnstickEntity: moves an entity out of solid if it is in there. Returns whether it is outside now.
unsafe fn unstick(ent: Ed) -> bool {
    if sv_gameplayfix_nudgeoutofsolid.integer != 0 && sv_gameplayfix_nudgeoutofsolid_separation.value >= 0.0 {
        let old = *ent.origin();
        return match PHYS_NudgeOutOfSolid(prog(), ent) {
            UNSTICK_GOOD => true,
            UNSTICK_UNSTUCK => {
                let [x, y, z] = sub(*ent.origin(), old).map(f64::from);
                Con_DPrintf(c"NudgeOutOfSolid fixed stuck entity %i (classname \"%s\") with offset %f %f %f.\n".as_ptr(), ent.num(), ent.classname_str(), x, y, z);
                true
            }
            UNSTICK_STUCK => {
                Con_DPrintf(c"^3NudgeOutOfSolid couldn't fix stuck entity %i (classname \"%s\").\n".as_ptr(), ent.num(), ent.classname_str());
                false
            }
            _ => {
                Con_Printf(c"NudgeOutOfSolid returned a value outside its enum.\n".as_ptr());
                false
            }
        };
    }

    let wanted = if ent.num() <= maxclients() { sv_gameplayfix_unstickplayers.integer } else { sv_gameplayfix_unstickentities.integer };
    if wanted == 0 {
        return false;
    }
    let mut offset = [0.0; 3];
    match PHYS_UnstickEntityReturnOffset(prog(), ent, offset.as_mut_ptr()) {
        UNSTICK_GOOD => true,
        UNSTICK_UNSTUCK => {
            let [x, y, z] = offset.map(f64::from);
            Con_DPrintf(c"Unstuck entity %i (classname \"%s\") with offset %f %f %f.\n".as_ptr(), ent.num(), ent.classname_str(), x, y, z);
            true
        }
        UNSTICK_STUCK => {
            offset = sub(*ent.oldorigin(), *ent.origin());
            if !PHYS_TestEntityPosition(prog(), ent, offset.as_mut_ptr()) {
                Con_DPrintf(c"Unstuck entity %i (classname \"%s\") by restoring oldorigin.\n".as_ptr(), ent.num(), ent.classname_str());
                return true;
            }
            Con_DPrintf(c"^3Stuck entity %i (classname \"%s\").\n".as_ptr(), ent.num(), ent.classname_str());
            false
        }
        _ => {
            Con_Printf(c"UnstickEntityReturnOffset returned a value outside its enum.\n".as_ptr());
            false
        }
    }
}

/// SV_NudgeOutOfSolid_PivotIsKnownGood: `pivot` (relative to the origin) is not in solid. Lets the box grow from there,
/// side by side, and moves away from what it meets. The entity is only moved if that works for all sides.
pub unsafe fn nudge_from_pivot(ent: Ed, pivot: V3) -> bool {
    let mut stuckorigin = *ent.origin();
    let (stuckmins, stuckmaxs) = (*ent.mins(), *ent.maxs());
    let (mut goodmins, mut goodmaxs) = (pivot, pivot);
    for bump in 0..6 {
        let coord = 2 - (bump >> 1);
        let upper = bump & 1 != 0;
        let mut tries = 0;
        loop {
            let mut test = stuckorigin;
            test[coord] += if upper { stuckmaxs[coord] - goodmaxs[coord] } else { stuckmins[coord] - goodmins[coord] };
            let trace = trace_box(stuckorigin, goodmins, goodmaxs, test, MOVE_NOMONSTERS, ent, masks_of(ent), extendmovelength());
            if trace.bmodelstartsolid {
                return false;
            }
            if trace.fraction >= 1.0 {
                break;
            }
            if tries >= 10 {
                return false;
            }
            let back = core::array::from_fn(|i| (trace.endpos[i] - test[i] as f64) as f32);
            let nudge = dot(normal(&trace), back) + 0.03125;
            stuckorigin = ma(stuckorigin, nudge, normal(&trace));
            tries += 1;
        }
        if upper {
            goodmaxs[coord] = stuckmaxs[coord];
        } else {
            goodmins[coord] = stuckmins[coord];
        }
    }
    *ent.origin() = stuckorigin;
    true
}
