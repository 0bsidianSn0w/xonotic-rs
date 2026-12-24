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

//! Where entities are: the area grid of the server's world, and the triggers an entity is in.

use super::edict::{execute, global, model_by_index, prog, Ed, SelfOther};
use super::engine::*;
use super::math::{add, int, overlap, V3};
use super::trace::update_frames;
use super::*;
use crate::matrix::Matrix4x4;
use crate::world::xrs_world_entitiesinbox;

/// SV_EntitiesInBox. Returns how many of the list are valid.
pub unsafe fn entities_in_box(mins: V3, maxs: V3, list: *mut EdictList) -> usize {
    let n = search(mins, maxs, MAX_EDICTS as i32, list.cast());
    if n > MAX_EDICTS as i32 {
        // this never happens
        Con_Printf(c"SV_EntitiesInBox returned %i edicts, max was %i\n".as_ptr(), n, MAX_EDICTS as i32);
        return MAX_EDICTS;
    }
    n.max(0) as usize
}

unsafe fn search(mins: V3, maxs: V3, maxedicts: i32, list: *mut Ed) -> i32 {
    if maxedicts < 1 || list.is_null() {
        return 0;
    }
    if sv_areadebug.integer != 0 {
        return search_all(mins, maxs, maxedicts, list);
    }
    let world = xrs_svphys_env.world;
    let prog = (*world).prog.cast::<crate::sys::prvm_prog_t>();
    // no map is loaded
    if prog.is_null() || (*prog).num_edicts < 1 {
        return 0;
    }
    let n = xrs_world_entitiesinbox(world, mins.as_ptr(), maxs.as_ptr(), maxedicts, list.cast(), (*prog).edicts, (*prog).max_edicts);
    if n < 0 {
        // a damaged list
        PRVM_EDICT_NUM_ERROR(prog, n as u32, c"world.c".as_ptr(), 0);
    }
    n
}

/// sv_areadebug: looks at every entity
unsafe fn search_all(mins: V3, maxs: V3, maxedicts: i32, list: *mut Ed) -> i32 {
    let mut n = 0;
    for i in 1..(*prog()).num_edicts {
        let ed = Ed::of(i, 691);
        if !ed.free() && overlap(*ed.absmin(), *ed.absmax(), mins, maxs) {
            *list.add(n as usize) = ed;
            n += 1;
            if n == maxedicts {
                break;
            }
        }
    }
    n
}

/// SV_LinkEdict_TouchAreaGrid_Call: `touch` is a trigger, and `ent` is in it
pub unsafe fn touch_trigger(touch: Ed, ent: Ed) {
    *global::self_() = touch.num();
    *global::other() = ent.num();
    *global::time() = time() as f32;
    *global::trace_allsolid() = 0.0;
    *global::trace_startsolid() = 0.0;
    *global::trace_fraction() = 1.0;
    *global::trace_inwater() = 0.0;
    *global::trace_inopen() = 1.0;
    *global::trace_endpos() = *touch.origin();
    *global::trace_plane_normal() = [0.0, 0.0, 1.0];
    *global::trace_plane_dist() = 0.0;
    *global::trace_ent() = ent.num();
    *global::trace_dpstartcontents() = 0.0;
    *global::trace_dphitcontents() = 0.0;
    *global::trace_dphitq3surfaceflags() = 0.0;
    *global::trace_dphittexturename() = 0;
    execute(*touch.touch(), c"QC function self.touch is missing");
}

static mut TRIGGERS: EdictList = NO_EDICTS;

/// SV_LinkEdict_TouchAreaGrid: runs the touch functions of all triggers the entity is in
pub unsafe fn touch_triggers(ent: Ed) {
    if ent.is_world() || ent.free() || *ent.solid() == SOLID_NOT as f32 {
        return;
    }
    let (mins, maxs) = ((*ent.private()).areamins, (*ent.private()).areamaxs);
    // the list is made before the first call, as touch functions can change the grid; if one of them gets back here,
    // it overwrites the list, and this goes on with that one
    let list = &raw mut TRIGGERS;
    let n = entities_in_box(mins, maxs, list);
    let old = SelfOther::save();
    for i in 0..n {
        let touch = (*list)[i];
        if touch != ent && int(*touch.solid()) == SOLID_TRIGGER && *touch.touch() != 0 {
            touch_trigger(touch, ent);
        }
    }
    old.restore();
}

/// SV_LinkEdict followed by SV_LinkEdict_TouchAreaGrid
#[inline]
pub unsafe fn link_and_touch(ent: Ed) {
    link(ent);
    touch_triggers(ent);
}

/// The box around a rotated box
fn rotate_box(mins: V3, maxs: V3, angles: V3) -> (V3, V3) {
    let m = Matrix4x4::from_quake_entity([0.0; 3], angles, 1.0);
    let corner = |i: usize| m.transform(&core::array::from_fn(|axis| if i >> axis & 1 != 0 { maxs[axis] } else { mins[axis] }));
    let (mut low, mut high) = (corner(0), corner(0));
    for i in 1..8 {
        for (axis, u) in corner(i).into_iter().enumerate() {
            if low[axis] > u {
                low[axis] = u;
            }
            if high[axis] < u {
                high[axis] = u;
            }
        }
    }
    (low, high)
}

/// the box an entity takes, relative to its origin
unsafe fn relative_box(ent: Ed, model: *mut crate::sys::model_t) -> (V3, V3) {
    if *ent.movetype() == MOVETYPE_PHYSICS as f32 {
        return rotate_box(*ent.mins(), *ent.maxs(), *ent.angles());
    }
    // SOLID_BSP without a model is valid, QuakeC sets entities up like that
    if *ent.solid() != SOLID_BSP as f32 || model.is_null() {
        return (*ent.mins(), *ent.maxs());
    }
    if (*model).TraceBox.is_none() {
        Con_DPrintf(c"edict %i: SOLID_BSP with non-collidable model\n".as_ptr(), ent.num());
    }
    let (angles, avelocity) = (*ent.angles(), *ent.avelocity());
    let turns = |axis: usize| angles[axis] != 0.0 || avelocity[axis] != 0.0;
    if turns(0) || turns(2) {
        ((*model).rotatedmins, (*model).rotatedmaxs)
    } else if turns(1) {
        ((*model).yawmins, (*model).yawmaxs)
    } else {
        ((*model).normalmins, (*model).normalmaxs)
    }
}

/// SV_LinkEdict: puts an entity where it is now into the area grid
pub unsafe fn link(ent: Ed) {
    if ent.is_world() || ent.free() {
        return;
    }
    let mut modelindex = int(*ent.modelindex());
    if !(0..MAX_MODELS).contains(&modelindex) {
        Con_Printf(c"edict %i: SOLID_BSP with invalid modelindex!\n".as_ptr(), ent.num());
        modelindex = 0;
    }
    let model = model_by_index(modelindex);
    update_frames(ent, model);

    let (mins, maxs) = relative_box(ent, model);
    let origin = *ent.origin();
    let (mut mins, mut maxs) = (add(origin, mins), add(origin, maxs));
    if sv_legacy_bbox_expand.integer != 0 {
        // Items are easier to pick up, also from shelves. The others: moves stop a bit before what they hit, so boxes
        // that don't quite touch must be checked too.
        let side = if ent.int_flags() & FL_ITEM != 0 { 15.0 } else { 1.0 };
        for (axis, by) in [side, side, 1.0].into_iter().enumerate() {
            mins[axis] -= by;
            maxs[axis] += by;
        }
    }
    *ent.absmin() = mins;
    *ent.absmax() = maxs;
    World_LinkEdict(xrs_svphys_env.world, ent, mins.as_ptr(), maxs.as_ptr(), sv_areagrid_link_SOLID_NOT.integer != 0);
}

/// # Safety
/// As the C: an edict of the server
#[no_mangle]
pub unsafe extern "C" fn xrs_sv_linkedict(ent: Ed) {
    link(ent)
}
/// # Safety
/// As the C: an edict of the server
#[no_mangle]
pub unsafe extern "C" fn xrs_sv_touchareagrid(ent: Ed) {
    touch_triggers(ent)
}
/// # Safety
/// As the C: edicts of the server
#[no_mangle]
pub unsafe extern "C" fn xrs_sv_touchareagrid_call(touch: Ed, ent: Ed) {
    touch_trigger(touch, ent)
}
/// # Safety
/// As the C: vectors of 3 floats, a list with room for `maxedicts`
#[no_mangle]
pub unsafe extern "C" fn xrs_sv_entitiesinbox(mins: *const f32, maxs: *const f32, maxedicts: i32, list: *mut Ed) -> i32 {
    search(*mins.cast(), *maxs.cast(), maxedicts, list)
}
