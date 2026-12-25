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

//! Entities of the program: where they are, their size and model, what of them is kept or copied, and their movement as
//! that of a player.

use super::vm::*;
use crate::clinput::mover::Mover;
use crate::matrix::Matrix4x4;
use crate::particles::random::lhrandom;
use crate::sys::{model_t, prvm_edict_t};
use crate::svphys::math::angle_vectors;
use core::ffi::{c_char, c_int, CStr};

extern "C" {
    fn strcmp(a: *const c_char, b: *const c_char) -> c_int;
}

/// PRVM_EDICT_MARK_WAIT_FOR_SETORIGIN, PRVM_EDICT_MARK_SETORIGIN_CAUGHT
const WAIT_FOR_SETORIGIN: c_int = -1;
const SETORIGIN_CAUGHT: c_int = -2;

/// The edict of a parameter if it can be changed: None, with a warning, for the world and free ones.
#[inline(always)]
pub(super) unsafe fn usable(vm: Vm, ed: *mut prvm_edict_t, func: &CStr, verb: &CStr) -> bool {
    if ed != (*vm.0).edicts && !(*ed).free {
        return true;
    }
    unusable(vm, ed, func, verb);
    false
}
#[cold]
#[inline(never)]
unsafe fn unusable(vm: Vm, ed: *mut prvm_edict_t, func: &CStr, verb: &CStr) {
    let what = if ed == (*vm.0).edicts { c"world" } else { c"free" };
    warning!(vm, c"%s: can not %s %s entity\n", func.as_ptr(), verb.as_ptr(), what.as_ptr());
}

/// #1 void(vector ang) makevectors
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_makevectors(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_makevectors", 1);
    let axes = angle_vectors(vm.vector(PARM0));
    set3(global!(vm, v_forward), axes.forward);
    set3(global!(vm, v_right), axes.right);
    set3(global!(vm, v_up), axes.up);
}

/// #2 void(entity e, vector o) setorigin
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_setorigin(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_setorigin", 2);
    let ed = edict!(vm, vm.int(PARM0));
    if !usable(vm, ed, c"setorigin", c"modify") {
        return;
    }
    set3(field!(vm, ed, origin), vm.vector(PARM1));
    let private = (*ed).priv_.required;
    if (*private).mark == WAIT_FOR_SETORIGIN {
        (*private).mark = SETORIGIN_CAUGHT;
    }
    (env().link_edict)(ed);
}

/// SetMinMaxSize: the box of an entity
#[inline(always)]
unsafe fn set_size(vm: Vm, ed: *mut prvm_edict_t, mins: Vec3, maxs: Vec3) {
    if (0..3).any(|i| mins[i] > maxs[i]) {
        vm.error()(c"SetMinMaxSize: backwards mins/maxs".as_ptr());
    }
    set3(field!(vm, ed, mins), mins);
    set3(field!(vm, ed, maxs), maxs);
    set3(field!(vm, ed, size), core::array::from_fn(|i| maxs[i] - mins[i]));
    (env().link_edict)(ed);
}

/// #4 void(entity e, vector min, vector max) setsize
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_setsize(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_setsize", 3);
    let ed = edict!(vm, vm.int(PARM0));
    if !usable(vm, ed, c"setsize", c"modify") {
        return;
    }
    set_size(vm, ed, vm.vector(PARM1), vm.vector(PARM2));
    (env().link_edict)(ed);
}

/// how many models ahead to read: their names are the first thing in them, each in a line of its own
const AHEAD: usize = 6;

/// the first model of this name in a list, up to the first empty place if `dense`
#[inline(always)]
unsafe fn find_model(models: *const *mut model_t, name: *const c_char, dense: bool) -> Option<usize> {
    for i in 0..MAX_MODELS {
        if i + AHEAD < MAX_MODELS {
            prefetch(*models.add(i + AHEAD));
        }
        let model = *models.add(i);
        if model.is_null() {
            if dense {
                return None;
            }
        } else if *model.cast::<c_char>() == *name && strcmp(model.cast(), name) == 0 {
            return Some(i);
        }
    }
    None
}
/// the models the program itself has loaded: number -1 is the first
#[inline(always)]
unsafe fn own_models() -> *mut *mut model_t {
    (&raw mut (*env().cl).csqc_model_precache).cast()
}

/// the fields of an entity for a model: its name and number, and the box around it
#[inline(always)]
unsafe fn put_model(vm: Vm, ed: *mut prvm_edict_t, model: *mut model_t, index: c_int) {
    *field!(vm, ed, model).cast::<c_int>() = (env().set_enginestring)(vm.0, model.cast());
    *field!(vm, ed, modelindex) = index as f32;
}

/// #3 void(entity e, string m) setmodel
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_setmodel(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_setmodel", 2);
    let ed = edict!(vm, vm.int(PARM0));
    *field!(vm, ed, modelindex) = 0.0;
    *field!(vm, ed, model).cast::<c_int>() = 0;

    let name = vm.string(PARM1);
    let model;
    if let Some(i) = find_model(own_models(), name, true) {
        model = *own_models().add(i);
        put_model(vm, ed, model, !(i as c_int));
    } else {
        // the server's
        let models: *const *mut model_t = (&raw const (*env().cl).model_precache).cast();
        let found = find_model(models, name, false);
        // (without one of that name the C goes on with the last model, if there are that many)
        model = *models.add(found.unwrap_or(MAX_MODELS - 1));
        if let Some(i) = found {
            put_model(vm, ed, model, i as c_int);
        }
    }
    if model.is_null() {
        set_size(vm, ed, [0.0; 3], [0.0; 3]);
        warning!(vm, c"setmodel: model '%s' not precached\n", name);
    } else {
        set_size(vm, ed, (*model).normalmins, (*model).normalmaxs);
    }
}

/// #333 void(entity e, float mdlindex) setmodelindex
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_setmodelindex(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_setmodelindex", 2);
    let ed = edict!(vm, vm.int(PARM0));
    let index = vm.float_int(PARM1);
    *field!(vm, ed, model).cast::<c_int>() = 0;
    *field!(vm, ed, modelindex) = 0.0;
    if index == 0 {
        return;
    }
    let model = model_by_index(index);
    if model.is_null() {
        warning!(vm, c"VM_CL_setmodelindex: null model\n");
        return;
    }
    put_model(vm, ed, model, index);
    set_size(vm, ed, (*model).normalmins, (*model).normalmaxs);
}

/// #334 string(float mdlindex) modelnameforindex
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_modelnameforindex(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_modelnameforindex", 1);
    let model = model_by_index(vm.float_int(PARM0));
    vm.return_int(if model.is_null() { 0 } else { (env().set_enginestring)(prog, model.cast()) });
}

/// #20 void(string s) precache_model: returns its number
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_precache_model(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_precache_model", 1);
    let name = vm.string(PARM0);
    if let Some(i) = find_model(own_models(), name, true) {
        vm.return_float(!(i as c_int) as f32);
        return;
    }
    vm.return_float(0.0);
    // models within the map belong to it
    let parent = if *name == b'*' as c_char { (&raw const (*env().cl).model_name).cast::<[c_char; 128]>().add(1).cast() } else { core::ptr::null() };
    let model = (env().model_for_name)(name, false, false, parent);
    if model.is_null() || !(*model).loaded {
        warning!(vm, c"VM_CL_precache_model: model \"%s\" not found\n", name);
        return;
    }
    match (0..MAX_MODELS).find(|&i| (*own_models().add(i)).is_null()) {
        Some(i) => {
            *own_models().add(i) = model;
            vm.return_float(!(i as c_int) as f32);
        }
        None => warning!(vm, c"VM_CL_precache_model: no free models\n"),
    }
}

/// #400 void(entity from, entity to) copyentity
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_copyentity(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_copyentity", 2);
    let from = edict!(vm, vm.int(PARM0));
    if !usable(vm, from, c"copyentity", c"read") {
        return;
    }
    let to = edict!(vm, vm.int(PARM1));
    if !usable(vm, to, c"copyentity", c"modify") {
        return;
    }
    if from != to {
        core::ptr::copy_nonoverlapping((*from).fields.fp, (*to).fields.fp, (*prog).entityfields as usize);
    }
    (env().link_edict)(to);
}

// EF_* and RENDER_*
const EF_ADDITIVE: c_int = 32;
const EF_FULLBRIGHT: c_int = 512;
const EF_NOSHADOW: c_int = 4096;
const EF_NODEPTHTEST: c_int = 8192;
const EF_DOUBLESIDED: c_int = 32768;
const RENDER_SHADOW: c_int = 65536;
const RENDER_LIGHT: c_int = 131072;
const RENDER_NODEPTHTEST: c_int = 1048576;
const RENDER_ADDITIVE: c_int = 2097152;
const RENDER_DOUBLESIDED: c_int = 4194304;
/// RF_USEAXIS
const USE_AXIS: c_int = 16;

/// #69 void(entity e) makestatic: from now on it is only drawn, and the entity is free
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_makestatic(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_makestatic", 1);
    let ed = edict!(vm, vm.int(PARM0));
    if !usable(vm, ed, c"makestatic", c"modify") {
        return;
    }
    let cl = env().cl;
    if (*cl).num_static_entities < (*cl).max_static_entities {
        let to = (*cl).static_entities.offset((*cl).num_static_entities as isize);
        (*cl).num_static_entities += 1;
        core::ptr::write_bytes(to, 0, 1);
        let render = &mut (*to).render;
        let int = |f: *mut f32| float_to_int(*f);
        // what is 0 is as usual
        let or_one = |v: f32| if v == 0.0 { 1.0 } else { v };
        let or_white = |v: Vec3| if length2(v) == 0.0 { [1.0; 3] } else { v };
        render.model = model_by_index(int(field!(vm, ed, modelindex)));
        render.framegroupblend[0].frame = int(field!(vm, ed, frame));
        render.framegroupblend[0].lerp = 1.0;
        // torches out of sync
        render.framegroupblend[0].start = lhrandom(-10.0, 9.0);
        render.skinnum = int(field!(vm, ed, skin));
        render.effects = int(field!(vm, ed, effects));
        render.alpha = or_one(*field!(vm, ed, alpha));
        render.scale = or_one(*field!(vm, ed, scale));
        render.colormod = or_white(get3(field!(vm, ed, colormod)));
        render.glowmod = or_white(get3(field!(vm, ed, glowmod)));

        let origin = get3(field!(vm, ed, origin));
        let matrix = if int(field!(vm, ed, renderflags)) & USE_AXIS != 0 {
            let mut m = from_columns(vm.directions(), origin);
            m.scale_rotation(render.scale as f64);
            // (Matrix4x4_Scale has the origin times 1)
            m
        } else {
            from_angles(origin, get3(field!(vm, ed, angles)), render.scale)
        };
        *(&raw mut render.matrix).cast::<Matrix4x4>() = matrix;

        let has = |effect: c_int| render.effects & effect != 0;
        let mut flags = 0;
        let mut set = |on: bool, flag: c_int| flags |= if on { flag } else { 0 };
        set(!on(env().r_fullbright) && !has(EF_FULLBRIGHT), RENDER_LIGHT);
        // nothing transparent has a shadow
        set(!has(EF_NOSHADOW | EF_ADDITIVE | EF_NODEPTHTEST) && render.alpha >= 1.0, RENDER_SHADOW);
        set(has(EF_NODEPTHTEST), RENDER_NODEPTHTEST);
        set(has(EF_ADDITIVE), RENDER_ADDITIVE);
        set(has(EF_DOUBLESIDED), RENDER_DOUBLESIDED);
        render.flags = flags;
        render.allowdecals = 1;
        (env().update_render_entity)(render);
    } else {
        (env().printf)(c"Too many static entities".as_ptr());
    }
    (env().edict_free)(prog, ed);
}

// PMF_*: as in FTEQW
const PMF_JUMP_HELD: c_int = 1;
const PMF_DUCKED: c_int = 4;
const PMF_ONGROUND: c_int = 8;

/// #347 void([entity e]) runstandardplayerphysics: moves the entity by the input_* globals, or if there is none (that
/// use is deprecated) a player that is in the pmove_* globals
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_runplayerphysics(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_runplayerphysics", 0, 1);
    let ed = if vm.argc() == 1 { edict!(vm, vm.int(PARM0)) } else { (*prog).edicts };
    let world = ed == (*prog).edicts;
    let mut s = Mover::zeroed();
    if world {
        s.origin = get3(global!(vm, pmove_org));
        s.velocity = get3(global!(vm, pmove_vel));
        s.mins = get3(global!(vm, pmove_mins));
        s.maxs = get3(global!(vm, pmove_maxs));
        s.waterjumptime = *global!(vm, pmove_waterjumptime);
        s.cmd.canjump = float_to_int(*global!(vm, pmove_jump_held)) == 0;
    } else {
        s.ent = ed;
        s.origin = get3(field!(vm, ed, origin));
        s.velocity = get3(field!(vm, ed, velocity));
        s.mins = get3(field!(vm, ed, mins));
        s.maxs = get3(field!(vm, ed, maxs));
        let flags = float_to_int(*field!(vm, ed, pmove_flags));
        s.crouched = flags & PMF_DUCKED != 0;
        s.cmd.canjump = flags & PMF_JUMP_HELD == 0;
    }
    s.cmd.viewangles = get3(global!(vm, input_angles));
    [s.cmd.forwardmove, s.cmd.sidemove, s.cmd.upmove] = get3(global!(vm, input_movevalues));
    s.cmd.buttons = float_to_int(*global!(vm, input_buttons));
    s.cmd.frametime = *global!(vm, input_timelength) as f64;
    s.cmd.jump = s.cmd.buttons & 2 != 0;
    s.cmd.crouch = s.cmd.buttons & 16 != 0;

    (env().playermove)(&mut s);

    if world {
        set3(global!(vm, pmove_org), s.origin);
        set3(global!(vm, pmove_vel), s.velocity);
        *global!(vm, pmove_jump_held) = !s.cmd.canjump as i32 as f32;
        *global!(vm, pmove_waterjumptime) = s.waterjumptime;
    } else {
        set3(field!(vm, ed, origin), s.origin);
        set3(field!(vm, ed, velocity), s.velocity);
        let flag = |on: bool, flag: c_int| if on { flag } else { 0 };
        *field!(vm, ed, pmove_flags) = (flag(s.crouched, PMF_DUCKED) | flag(!s.cmd.canjump, PMF_JUMP_HELD) | flag(s.onground, PMF_ONGROUND)) as f32;
    }
}
