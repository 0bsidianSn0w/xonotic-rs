// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/clvm_cmds.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! walkmove: a step of a monster, up and down stairs, but not off an edge.

use super::entities::usable;
use super::traces::{endpos, hit_entity, on_ground, point_contents, set_globals, Mover, FL_ONGROUND, MOVE_NOMONSTERS, MOVE_NORMAL};
use super::vm::*;
use crate::particles::verts::sin_cos;
use crate::sys::prvm_edict_t;
use core::ffi::c_int;

// FL_*
const FL_FLY: c_int = 1;
const FL_SWIM: c_int = 2;
const FL_PARTIALGROUND: c_int = 1024;
/// SUPERCONTENTS_LIQUIDSMASK
const LIQUIDS: c_int = 14;

#[inline(always)]
fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// CL_movestep: adjusted for slopes and stairs. If it isn't possible, false and nothing moves.
unsafe fn step(vm: Vm, ent: *mut prvm_edict_t, movement: Vec3, set_trace: bool) -> bool {
    let origin = field!(vm, ent, origin);
    let flags = field!(vm, ent, flags);
    let (mins, maxs) = (get3(field!(vm, ent, mins)), get3(field!(vm, ent, maxs)));
    let mover = Mover::of(ent, MOVE_NORMAL);
    let sweep = |start: &Vec3, end: &Vec3| {
        let mut networkentity = 0;
        let trace = mover.sweep(start, &mins, &maxs, end, &mut networkentity);
        if set_trace {
            set_globals(vm, &trace, networkentity);
        }
        trace
    };
    let start = get3(origin);

    // those that fly don't step up: with a try to get nearer to the height of the enemy, then without
    if float_to_int(*flags) & (FL_SWIM | FL_FLY) != 0 {
        for i in 0..2 {
            let mut end = add(start, movement);
            let enemy = edict!(vm, *field!(vm, ent, enemy).cast::<c_int>());
            let has_enemy = enemy != (*vm.0).edicts;
            if i == 0 && has_enemy {
                let above = start[2] - *field!(vm, enemy, origin).add(2);
                if above > 40.0 {
                    end[2] -= 8.0;
                }
                if above < 30.0 {
                    end[2] += 8.0;
                }
            }
            let trace = sweep(&start, &end);
            if trace.fraction == 1.0 {
                let end = endpos(&trace);
                if float_to_int(*flags) & FL_SWIM != 0 && point_contents(&end) & LIQUIDS == 0 {
                    // out of the water
                    return false;
                }
                set3(origin, end);
                (env().link_edict)(ent);
                return true;
            }
            if !has_enemy {
                break;
            }
        }
        return false;
    }

    // down from a step above where it wants to go
    let height = (*env().stepheight).value;
    let mut from = add(start, movement);
    from[2] += height;
    let mut end = from;
    end[2] -= height * 2.0;
    let mut trace = sweep(&from, &end);
    if trace.startsolid {
        from[2] -= height;
        trace = sweep(&from, &end);
        if trace.startsolid {
            return false;
        }
    }
    if trace.fraction == 1.0 {
        if float_to_int(*flags) & FL_PARTIALGROUND == 0 {
            // off an edge
            return false;
        }
        // the ground was pulled out from under it: it falls
        set3(origin, add(get3(origin), movement));
        (env().link_edict)(ent);
        *flags = (float_to_int(*flags) & !FL_ONGROUND) as f32;
        return true;
    }

    set3(origin, endpos(&trace));
    if !on_ground(vm, ent, MOVE_NOMONSTERS) {
        if float_to_int(*flags) & FL_PARTIALGROUND != 0 {
            // most of the floor is gone, and it tries to get back
            (env().link_edict)(ent);
            return true;
        }
        set3(origin, start);
        return false;
    }
    if float_to_int(*flags) & FL_PARTIALGROUND != 0 {
        *flags = (float_to_int(*flags) & !FL_PARTIALGROUND) as f32;
    }
    *field!(vm, ent, groundentity).cast::<c_int>() = hit_entity(vm, &trace);
    (env().link_edict)(ent);
    true
}

/// #32 float(float yaw, float dist[, float settrace]) walkmove
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_walkmove(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_walkmove", 2, 3);
    vm.return_float(0.0);
    let this = *global!(vm, self_).cast::<c_int>();
    let ent = edict!(vm, this);
    if !usable(vm, ent, c"walkmove", c"modify") {
        return;
    }
    let (yaw, dist) = (vm.float(PARM0), vm.float(PARM1));
    let set_trace = vm.argc() >= 3 && vm.float(PARM2) != 0.0;
    if float_to_int(*field!(vm, ent, flags)) & (FL_ONGROUND | FL_FLY | FL_SWIM) == 0 {
        return;
    }
    let yaw = (yaw as f64 * core::f64::consts::PI * 2.0 / 360.0) as f32;
    let (sin, cos) = sin_cos(yaw as f64);
    let movement = [(cos * dist as f64) as f32, (sin * dist as f64) as f32, 0.0];
    vm.return_float(step(vm, ent, movement, set_trace) as i32 as f32);
}
