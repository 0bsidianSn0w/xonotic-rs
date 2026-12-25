// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/svvm_cmds.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Where an edict is, with all it is attached to; gettaginfo; and the two skeleton builtins that aren't the client's.

use super::vm::*;
use crate::clvm::skel;
use crate::matrix::Matrix4x4;
use crate::modload::{xrs_modload_extendedtaginfo, xrs_modload_tagmatrix};
use crate::sys::{modtype_e, prvm_edict_t};
use core::ffi::{c_char, c_int};
use core::ptr::null;

/// SV_GetPitchSign; without a model it depends on more
#[inline(always)]
unsafe fn pitchsign(vm: Vm, ed: *mut prvm_edict_t) -> f32 {
    let model = model_of(vm, ed);
    if model.is_null() {
        (server().pitchsign)(vm.0, ed) as f32
    } else if (*model).type_ == modtype_e::mod_alias {
        -1.0
    } else {
        1.0
    }
}

/// SV_GetEntityMatrix: an edict's own origin, angles and scale; with `view` those of what a player sees
#[inline(always)]
pub(crate) unsafe fn entity_matrix(vm: Vm, ed: *mut prvm_edict_t, view: bool) -> Matrix4x4 {
    let mut scale = *field!(vm, ed, scale);
    if scale == 0.0 {
        scale = 1.0;
    }
    let mut origin = get3(field!(vm, ed, origin));
    if view {
        origin[2] += *field!(vm, ed, view_ofs).add(2);
        return from_angles(origin, get3(field!(vm, ed, v_angle)), scale * (*server().viewmodel_scale).value);
    }
    let mut angles = get3(field!(vm, ed, angles));
    angles[0] *= pitchsign(vm, ed);
    from_angles(origin, angles, scale)
}

/// SV_GetEntityMatrix
///
/// # Safety
/// `prog` is the server's program, `ent` one of its edicts.
#[no_mangle]
pub unsafe extern "C" fn xrs_svvm_entitymatrix(prog: *mut Prog, ent: *mut prvm_edict_t, out: *mut Matrix4x4, viewmatrix: bool) {
    *out = entity_matrix(Vm(prog), ent, viewmatrix);
}

/// SV_GetEntityLocalTagMatrix: the matrix of a tag (from 0) in its model; None if there is none to ask for. The error is
/// that the model doesn't have it, 4. `current`: the edict's animation is up to date.
#[inline(always)]
unsafe fn local_tag(vm: Vm, ed: *mut prvm_edict_t, tagindex: c_int, current: bool) -> Result<Option<Matrix4x4>, c_int> {
    if tagindex < 0 {
        return Ok(None);
    }
    let model = model_of(vm, ed);
    if model.is_null() || (*model).animscenes.is_null() {
        return Ok(None);
    }
    if !current || on(env().developer_extra) {
        update_animation(vm, ed, model);
    }
    let p = (*ed).priv_.server;
    let mut m = Matrix4x4::IDENTITY;
    match xrs_modload_tagmatrix(model, (&raw const (*p).frameblend).cast(), &raw const (*p).skeleton, tagindex, (&raw mut m).cast(), on(server().supporttagscale)) {
        0 => Ok(Some(m)),
        error => Err(error),
    }
}

/// SV_GetTagMatrix: the matrix of a tag (from 1, 0 is the edict itself) of an edict, through all it is attached to; and
/// 0, or 1 world, 2 free, 3 no such model number, 4 no such tag, 5 attached in a circle
#[inline(always)]
unsafe fn tag_matrix(vm: Vm, mut ed: *mut prvm_edict_t, mut tagindex: c_int) -> (c_int, Matrix4x4) {
    let fail = |code| (code, Matrix4x4::IDENTITY);
    if ed == (*vm.0).edicts {
        return fail(1);
    }
    if (*ed).free {
        return fail(2);
    }
    let modelindex = float_to_int(*field!(vm, ed, modelindex));
    if !(1..8192).contains(&modelindex) {
        return fail(3);
    }
    update_animation(vm, ed, model_by_index(modelindex));
    let mut out = Matrix4x4::IDENTITY;
    let mut depth = 0;
    loop {
        if depth >= 256 {
            return (5, out);
        }
        let local = match local_tag(vm, ed, tagindex.wrapping_sub(1), depth == 0) {
            Ok(m) => m,
            Err(code) if depth == 0 => return fail(code),
            Err(_) => None,
        };
        // the child's tag in this edict, then the edict itself. (Only at first both can be the identity.)
        let tag = match local {
            None if depth == 0 => out,
            m => m.unwrap_or(Matrix4x4::IDENTITY).concat(&out),
        };
        out = entity_matrix(vm, ed, false).concat(&tag);
        let parent = *field!(vm, ed, tag_entity).cast::<c_int>();
        if parent == 0 {
            break;
        }
        tagindex = float_to_int(*field!(vm, ed, tag_index));
        ed = edict!(vm, parent);
        depth += 1;
    }
    // the last one in the chain says whether a player holds all of it
    let player = *field!(vm, ed, viewmodelforclient).cast::<c_int>();
    if player != 0 {
        out = entity_matrix(vm, edict!(vm, player), true).concat(&out);
    }
    (0, out)
}

/// #452 vector(entity ent, float tagindex) gettaginfo (DP_QC_GETTAGINFO)
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_svvm_gettaginfo(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_SV_gettaginfo", 2);
    let ed = edict!(vm, vm.int(PARM0));
    let tagindex = vm.float_int(PARM1);
    let (code, matrix) = tag_matrix(vm, ed, tagindex);
    let origin = vm.set_directions(&matrix);
    vm.return_vector(origin);

    let model = model_of(vm, ed);
    // tag_matrix has done this but for those errors, with the same fields
    if matches!(code, 1..=3) || on(env().developer_extra) {
        update_animation(vm, ed, model);
    }
    // SV_GetExtendedTagInfo: the parent, name and matrix of the tag relative to its parent
    let mut parent = 0;
    let mut name = null::<c_char>();
    let mut local = Matrix4x4::IDENTITY;
    if tagindex >= 0 && !model.is_null() && (*model).num_bones != 0 {
        let p = (*ed).priv_.server;
        let blend = (&raw const (*p).frameblend).cast();
        if xrs_modload_extendedtaginfo(model, blend, &raw const (*p).skeleton, tagindex.wrapping_sub(1), &mut parent, &mut name, (&raw mut local).cast()) == 0 {
            parent = parent.wrapping_add(1);
        }
    }
    let [forward, left, up, offset] = columns(&local);
    *global!(vm, gettaginfo_parent) = parent as f32;
    *global!(vm, gettaginfo_name).cast::<c_int>() = if name.is_null() { 0 } else { vm.tempstring(name, strlen(name)) };
    set3(global!(vm, gettaginfo_forward), forward);
    set3(global!(vm, gettaginfo_right), left.map(|x| -x));
    set3(global!(vm, gettaginfo_up), up);
    set3(global!(vm, gettaginfo_offset), offset);

    let n = vm.num_for(ed);
    match code {
        1 => warning!(vm, c"gettagindex: can't affect world entity\n"),
        2 => warning!(vm, c"gettagindex: can't affect free entity\n"),
        3 => (env().dprintf)(c"SV_GetTagMatrix(entity #%i): null or non-precached model\n".as_ptr(), n),
        4 => (env().dprintf)(c"SV_GetTagMatrix(entity #%i): model has no tag with requested index %i\n".as_ptr(), n, tagindex),
        5 => (env().dprintf)(c"SV_GetTagMatrix(entity #%i): runaway loop at attachment chain\n".as_ptr(), n),
        _ => {}
    }
}

/// #264 float(float skel, entity ent, float modlindex, float retainfrac, float firstbone, float lastbone) skel_build
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_svvm_skel_build(prog: *mut Prog) {
    let vm = Vm(prog);
    let ed = edict!(vm, vm.int(PARM1));
    let model = model_by_index(vm.float_int(PARM2));
    skel::build(vm, ed, model, |blend, groups, model| (env().frameblend)(blend, groups, model, *server().time));
}

/// #276 float(float modlindex, string framename) frameforname: from 0, -1 if there is none
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_svvm_frameforname(prog: *mut Prog) {
    let vm = Vm(prog);
    let model = model_by_index(vm.float_int(PARM0));
    vm.return_float(skel::frame_named(model, vm.string(PARM1)));
}
