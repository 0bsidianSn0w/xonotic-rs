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

//! What the program asks the client: stats, entities the engine draws, past input, edicts in a sphere or box.

use super::vm::*;
use crate::matrix::Matrix4x4;
use crate::mesh::c_uint;
use crate::sys::prvm_edict_t;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::null_mut;

const MAX_CL_STATS: c_int = 256;

/// #330 float(float stnum) getstatf (EXT_CSQC)
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_getstatf(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_getstatf", 1);
    match (*env().cl).stats.get(vm.float_int(PARM0) as usize) {
        // the bits of a float
        Some(&stat) => vm.return_int(stat),
        None => {
            vm.return_float(0.0);
            warning!(vm, c"VM_CL_getstatf: index>=MAX_CL_STATS or index<0\n");
        }
    }
}

/// #331 float(float stnum[, float firstbit[, float bitcount]]) getstati (EXT_CSQC)
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_getstati(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_getstati", 1, 3);
    let index = vm.float_int(PARM0);
    let Some(&stat) = (*env().cl).stats.get(index as usize) else {
        vm.return_float(0.0);
        warning!(vm, c"VM_CL_getstati: index(%i) is >=MAX_CL_STATS(%i) or <0\n", index, MAX_CL_STATS);
        return;
    };
    let (first, count) = match vm.argc() {
        1 => (0, 32),
        2 => (vm.float_int(PARM1), 1),
        _ => (vm.float_int(PARM1), vm.float_int(PARM2)),
    };
    // (shifts by more than 31 or less than 0 count modulo 32, as x86 does them)
    vm.return_float(if count < 32 { stat.wrapping_shr(first as u32) & 1i32.wrapping_shl(count as u32).wrapping_sub(1) } else { stat } as f32);
}

/// #332 string(float firststnum) getstats (EXT_CSQC): four stats are the characters of a string
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_getstats(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_getstats", 1);
    let index = vm.float_int(PARM0);
    if !(0..=MAX_CL_STATS - 4).contains(&index) {
        vm.return_int(0);
        warning!(vm, c"VM_CL_getstats: index>MAX_CL_STATS-4 or index<0\n");
        return;
    }
    let mut text = [0 as c_char; 17];
    let stats = &(*env().cl).stats;
    let len = (env().strlcpy)(text.as_mut_ptr(), stats.as_ptr().add(index as usize).cast(), text.len(), c"VM_CL_getstats".as_ptr(), line!());
    vm.return_int((env().set_tempstring)(prog, text.as_ptr(), len));
}

/// #504 float(float entitynum, float whatfld) getentity, vector(float entitynum, float whatfld) getentityvec: an entity
/// that the engine draws
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_getentity(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_GetEntity", 2);
    let cl = &*env().cl;
    let num = vm.float_int(PARM0);
    if num < 0 || num >= cl.num_entities {
        vm.return_float(0.0);
        return;
    }
    let ent = &(*cl.entities.add(num as usize)).render;
    let matrix = &*(&raw const ent.matrix).cast::<Matrix4x4>();
    let add = |v: Vec3| {
        let o = matrix.origin();
        [v[0] + o[0], v[1] + o[1], v[2] + o[2]]
    };
    match vm.float_int(PARM1) {
        0 => vm.return_float(*cl.entities_active.add(num as usize) as f32),
        1 => vm.return_vector(matrix.origin()),
        2 => vm.return_vector(columns(matrix)[0]),
        3 => vm.return_vector(columns(matrix)[1].map(|x| -x)),
        4 => vm.return_vector(columns(matrix)[2]),
        5 => vm.return_float(matrix.scale() as f32),
        6 => vm.return_vector(vm.set_directions(matrix)),
        7 => vm.return_float(ent.alpha),
        8 => vm.return_vector(ent.colormod),
        9 => vm.return_vector(ent.colormap_pantscolor),
        10 => vm.return_vector(ent.colormap_shirtcolor),
        11 => vm.return_float(ent.skinnum as f32),
        12 => vm.return_vector(ent.mins),
        13 => vm.return_vector(ent.maxs),
        14 => vm.return_vector(add(ent.mins)),
        15 => vm.return_vector(add(ent.maxs)),
        16 => {
            let (a, d) = (&ent.render_modellight_ambient, &ent.render_modellight_diffuse);
            vm.return_vector(core::array::from_fn(|i| (a[i] as f64 + 0.5 * d[i] as f64) as f32));
        }
        _ => vm.return_float(0.0),
    }
}

/// #345 float(float framenum) getinputstate (EXT_CSQC)
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_getinputstate(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_getinputstate", 1);
    let cl = &*env().cl;
    let frame = c_uint(vm.float(PARM0));
    // the C goes on after one it found, so the last one counts
    let Some(cmd) = cl.movecmd.iter().rev().find(|c| c.sequence == frame) else {
        vm.return_float(0.0);
        return;
    };
    set3(global!(vm, input_angles), cmd.viewangles);
    *global!(vm, input_buttons) = cmd.buttons as f32;
    set3(global!(vm, input_movevalues), [cmd.forwardmove, cmd.sidemove, cmd.upmove]);
    *global!(vm, input_timelength) = cmd.frametime as f32;
    let (mins, maxs) = if cmd.crouch { (cl.playercrouchmins, cl.playercrouchmaxs) } else { (cl.playerstandmins, cl.playerstandmaxs) };
    set3(global!(vm, pmove_mins), mins);
    set3(global!(vm, pmove_maxs), maxs);
    vm.return_float(1.0);
}

/// Room for all edicts, for the two functions below; nothing they call comes back here.
struct Touched(core::cell::UnsafeCell<[*mut prvm_edict_t; MAX_EDICTS]>);
// SAFETY: programs run on one thread
unsafe impl Sync for Touched {}
static TOUCHED: Touched = Touched(core::cell::UnsafeCell::new([null_mut(); MAX_EDICTS]));

/// World_EntitiesInBox
unsafe fn in_box<'a>(mins: *const f32, maxs: *const f32) -> &'a [*mut prvm_edict_t] {
    let list = TOUCHED.0.get().cast::<*mut prvm_edict_t>();
    let n = (env().entities_in_box)(mins, maxs, MAX_EDICTS as c_int, list);
    core::slice::from_raw_parts(list, n.clamp(0, MAX_EDICTS as c_int) as usize)
}

/// the field that links the edicts found: `.chain`, or the last parameter
#[inline(always)]
unsafe fn chain_field(vm: Vm, error: &'static CStr) -> isize {
    let field = if vm.argc() == 3 { vm.int(PARM2) } else { (*vm.0).fieldoffsets.chain };
    // (the C lets a program write past the fields)
    if field < 0 || field >= (*vm.0).entityfields {
        vm.error()(error.as_ptr(), (*vm.0).name);
    }
    field as isize
}

/// #22 entity(vector org, float rad[, .entity tofield]) findradius
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_findradius(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_findradius", 2, 3);
    let chainfield = chain_field(vm, c"VM_CL_findradius: %s doesnt have the specified chain field !");
    let org = vm.vector(PARM0);
    let radius = vm.float(PARM1);
    let radius2 = radius * radius;
    let mins = org.map(|x| x - (radius + 1.0));
    let maxs = org.map(|x| x + (radius + 1.0));
    let touched = in_box(mins.as_ptr(), maxs.as_ptr());
    let solid_only = !on(env().blowupfallenzombies);
    let to_box = on(env().findradiusdistancetobox);
    let mut chain = 0;
    for (i, &ed) in touched.iter().enumerate() {
        if let Some(&next) = touched.get(i + 2) {
            prefetch(field!(vm, next, origin));
            prefetch(field!(vm, next, mins));
        }
        if solid_only && *field!(vm, ed, solid) == 0.0 {
            continue;
        }
        let (o, mins, maxs) = (get3(field!(vm, ed, origin)), get3(field!(vm, ed, mins)), get3(field!(vm, ed, maxs)));
        let d: Vec3 = core::array::from_fn(|i| {
            let d = org[i] - o[i];
            if to_box {
                // to the nearest point of the box
                d - if d >= mins[i] { if d < maxs[i] { d } else { maxs[i] } } else { mins[i] }
            } else {
                // to its middle
                d + -0.5 * mins[i] + -0.5 * maxs[i]
            }
        });
        if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < radius2 {
            *(*ed).fields.ip.offset(chainfield) = chain;
            chain = vm.num_for(ed);
        }
    }
    vm.return_int(chain);
}

/// #566 entity(vector mins, vector maxs[, .entity tofield]) findbox
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_findbox(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_findbox", 2, 3);
    let chainfield = chain_field(vm, c"VM_CL_findbox: %s doesnt have the specified chain field !");
    let mut chain = 0;
    for &ed in in_box((*prog).globals.fp.add(PARM0), (*prog).globals.fp.add(PARM1)) {
        *(*ed).fields.ip.offset(chainfield) = chain;
        chain = vm.num_for(ed);
    }
    vm.return_int(chain);
}
