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

//! Where an edict is, with all it is attached to: matrices of edicts, tags and bones.

use super::vm::*;
use crate::matrix::Matrix4x4;
use crate::modload::{xrs_modload_extendedtaginfo, xrs_modload_tagmatrix};
use crate::sys::{model_t, modtype_e, prvm_edict_t, skeleton_t};
use core::ffi::{c_char, c_int, CStr};
use core::ptr::null;

const RF_VIEWMODEL: c_int = 1;
const RF_USEAXIS: c_int = 16;

/// Matrix4x4_CreateFromQuakeEntity for any scale: for angles that are 0 the C stores 0 and not 0 * scale, which is
/// something else if the scale is negative or not a number.
#[inline]
fn from_angles(origin: Vec3, angles: Vec3, scale: f32) -> Matrix4x4 {
    let mut m = Matrix4x4::from_quake_entity(origin, angles, scale);
    if angles[2] == 0.0 {
        m.m[2][1] = 0.0;
        if angles[0] == 0.0 {
            m.m[0][2] = 0.0;
            m.m[1][2] = 0.0;
            m.m[2][0] = 0.0;
            if angles[1] == 0.0 {
                m.m[0][1] = 0.0;
                m.m[1][0] = 0.0;
            }
        }
    }
    m
}

/// CL_GetPitchSign: alias models have the pitch the other way round
#[inline(always)]
unsafe fn pitchsign(ed: *const prvm_edict_t) -> f32 {
    let model = model_of(ed);
    if !model.is_null() && (*model).type_ == modtype_e::mod_alias {
        -1.0
    } else {
        1.0
    }
}

/// CL_GetEntityMatrix: an edict's own origin, angles and scale
#[inline]
unsafe fn entity_matrix(vm: Vm, ed: *const prvm_edict_t) -> Matrix4x4 {
    let mut scale = *field!(vm, ed, scale);
    if scale == 0.0 {
        scale = 1.0;
    }
    let origin = get3(field!(vm, ed, origin));
    if float_to_int(*field!(vm, ed, renderflags)) & RF_USEAXIS != 0 {
        let v = |v: *const f32, scale: f32| get3(v).map(|x| x * scale);
        return from_columns([v(global!(vm, v_forward), scale), v(global!(vm, v_right), -scale), v(global!(vm, v_up), scale)], origin);
    }
    let mut angles = get3(field!(vm, ed, angles));
    angles[0] *= pitchsign(ed);
    from_angles(origin, angles, scale)
}

/// CL_GetEntityLocalTagMatrix: the matrix of a tag (from 0) in its model. None is the identity: no such model or no tag
/// asked for. An error is a tag the model doesn't have, 4.
#[inline]
unsafe fn local_tag(vm: Vm, ed: *mut prvm_edict_t, tagindex: c_int) -> Result<Option<Matrix4x4>, c_int> {
    if tagindex < 0 {
        return Ok(None);
    }
    let model = model_of(ed);
    if model.is_null() || (*model).animscenes.is_null() {
        return Ok(None);
    }
    update_animation(vm, ed, model);
    let p = (*ed).priv_.server;
    let mut m = Matrix4x4::IDENTITY;
    match xrs_modload_tagmatrix(model, (&raw const (*p).frameblend).cast(), &raw const (*p).skeleton, tagindex, (&raw mut m).cast(), on(env().supporttagscale)) {
        0 => Ok(Some(m)),
        error => Err(error),
    }
}

/// CL_GetTagMatrix's result
pub(super) struct Placed {
    /// 0, or 1 world, 2 free, 3 no model, 4 no such tag, 5 attached in a circle
    pub code: c_int,
    pub matrix: Matrix4x4,
    /// where the light of the whole thing is taken; only if `code` is 0
    pub shading_origin: Vec3,
}

/// CL_GetTagMatrix: the matrix of a tag (from 1, 0 is the edict itself) of an edict, through all it is attached to
pub(super) unsafe fn tag_matrix(vm: Vm, mut ed: *mut prvm_edict_t, mut tagindex: c_int) -> Placed {
    let fail = |code| Placed { code, matrix: Matrix4x4::IDENTITY, shading_origin: [0.0; 3] };
    if ed == (*vm.0).edicts {
        return fail(1);
    }
    if (*ed).free {
        return fail(2);
    }
    if model_of(ed).is_null() {
        return fail(3);
    }
    let mut out = Matrix4x4::IDENTITY;
    let mut depth = 0;
    loop {
        if depth >= 256 {
            return Placed { code: 5, matrix: out, shading_origin: [0.0; 3] };
        }
        let local = local_tag(vm, ed, tagindex.wrapping_sub(1));
        let local = match local {
            Ok(m) => m,
            Err(code) if depth == 0 => return fail(code),
            Err(_) => None,
        };
        // the child's tag in this edict, then the edict itself. (The identity has to be multiplied as well if there is
        // a child, as that turns some -0 into 0; at first both are the identity.)
        let tag = match local {
            None if depth == 0 => Matrix4x4::IDENTITY,
            m => m.unwrap_or(Matrix4x4::IDENTITY).concat(&out),
        };
        out = entity_matrix(vm, ed).concat(&tag);
        let parent = *field!(vm, ed, tag_entity).cast::<c_int>();
        if parent == 0 {
            break;
        }
        tagindex = float_to_int(*field!(vm, ed, tag_index));
        ed = edict!(vm, parent);
        depth += 1;
    }
    // the last one in the chain says whether all of it is relative to the view
    let shading_origin = if float_to_int(*field!(vm, ed, renderflags)) & RF_VIEWMODEL != 0 {
        let view = &*env().viewmatrix;
        out = view.concat(&out);
        view.origin()
    } else {
        out.origin()
    };
    Placed { code: 0, matrix: out, shading_origin }
}

/// CL_GetTagMatrix
///
/// # Safety
/// `prog` is a loaded program, `ent` one of its edicts; `returnshadingorigin` is null or has room for three floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_tagmatrix(prog: *mut Prog, out: *mut Matrix4x4, ent: *mut prvm_edict_t, tagindex: c_int, returnshadingorigin: *mut f32) -> c_int {
    let placed = tag_matrix(Vm(prog), ent, tagindex);
    *out = placed.matrix;
    if placed.code == 0 && !returnshadingorigin.is_null() {
        set3(returnshadingorigin, placed.shading_origin);
    }
    placed.code
}

/// CL_GetEntityMatrix
///
/// # Safety
/// As `xrs_clvm_tagmatrix`.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_entitymatrix(prog: *mut Prog, ent: *mut prvm_edict_t, out: *mut Matrix4x4, viewmatrix: bool) {
    *out = if viewmatrix { *env().viewmatrix } else { entity_matrix(Vm(prog), ent) };
}

/// CL_GetPitchSign
///
/// # Safety
/// `ent` is an edict.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_pitchsign(ent: *mut prvm_edict_t) -> c_int {
    pitchsign(ent) as c_int
}

/// #443 void(entity e, entity tagentity, string tagname) setattachment
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_setattachment(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_setattachment", 3);
    let e = edict!(vm, vm.int(PARM0));
    let tagentity = edict!(vm, vm.int(PARM1));
    let tagname = vm.string(PARM2);
    if e == (*prog).edicts {
        warning!(vm, c"setattachment: can not modify world entity\n");
        return;
    }
    if (*e).free {
        warning!(vm, c"setattachment: can not modify free entity\n");
        return;
    }
    let mut tagindex = 0;
    let (n, tn) = (vm.num_for(e), vm.num_for(tagentity));
    if tagentity != (*prog).edicts && !tagname.is_null() && *tagname != 0 {
        let model = model_by_index(float_to_int(*field!(vm, tagentity, modelindex)));
        if model.is_null() {
            (env().dprintf)(c"setattachment(edict %i, edict %i, string \"%s\"): tried to find tag named \"%s\" on entity %i but it has no model\n".as_ptr(), n, tn, tagname, tagname, tn);
        } else {
            tagindex = (env().tagindex)(model, float_to_int(*field!(vm, tagentity, skin)) as u32, tagname);
            if tagindex == 0 {
                (env().dprintf)(
                    c"setattachment(edict %i, edict %i, string \"%s\"): tried to find tag named \"%s\" on entity %i (model \"%s\") but could not find it\n".as_ptr(),
                    n,
                    tn,
                    tagname,
                    tagname,
                    tn,
                    (&raw const (*model).name) as *const c_char,
                );
            }
        }
    }
    *field!(vm, e, tag_entity).cast::<c_int>() = tn;
    *field!(vm, e, tag_index) = tagindex as f32;
}

/// #451 float(entity ent, string tagname) gettagindex (DP_QC_GETTAGINFO)
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_gettagindex(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_gettagindex", 2);
    let ed = edict!(vm, vm.int(PARM0));
    let name = vm.string(PARM1);
    if ed == (*prog).edicts {
        warning!(vm, c"VM_CL_gettagindex(entity #%i): can't affect world entity\n", vm.num_for(ed));
        return;
    }
    if (*ed).free {
        warning!(vm, c"VM_CL_gettagindex(entity #%i): can't affect free entity\n", vm.num_for(ed));
        return;
    }
    let mut tagindex = 0;
    let model = model_of(ed);
    if model.is_null() {
        (env().dprintf)(c"VM_CL_gettagindex(entity #%i): null or non-precached model\n".as_ptr(), vm.num_for(ed));
    } else {
        tagindex = (env().tagindex)(model, float_to_int(*field!(vm, ed, skin)) as u32, name);
        if tagindex == 0 && on(env().developer_extra) {
            (env().dprintf)(c"VM_CL_gettagindex(entity #%i): tag \"%s\" not found\n".as_ptr(), vm.num_for(ed), name);
        }
    }
    vm.return_float(tagindex as f32);
}

/// the parent, name and matrix of a tag (from 1) relative to its parent
struct Local {
    parent: c_int,
    name: *const c_char,
    matrix: Matrix4x4,
}

/// CL_GetExtendedTagInfo. (The C goes on with whatever a tag it doesn't find leaves: nothing.)
#[inline(always)]
unsafe fn extended(ed: *mut prvm_edict_t, model: *const model_t, tagindex: c_int) -> Local {
    let mut l = Local { parent: 0, name: null(), matrix: Matrix4x4::IDENTITY };
    if tagindex >= 0 && !model.is_null() && !(*model).animscenes.is_null() {
        let p = (*ed).priv_.server;
        let skeleton: *const skeleton_t = &raw const (*p).skeleton;
        if xrs_modload_extendedtaginfo(model, (&raw const (*p).frameblend).cast(), skeleton, tagindex.wrapping_sub(1), &mut l.parent, &mut l.name, (&raw mut l.matrix).cast()) == 0 {
            l.parent = l.parent.wrapping_add(1);
        }
    }
    l
}

/// #452 vector(entity ent, float tagindex) gettaginfo (DP_QC_GETTAGINFO)
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_gettaginfo(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_gettaginfo", 2);
    let ed = edict!(vm, vm.int(PARM0));
    let tagindex = vm.float_int(PARM1);
    let placed = tag_matrix(vm, ed, tagindex);
    let origin = vm.set_directions(&placed.matrix);
    vm.return_vector(origin);

    let model = model_of(ed);
    // for a tag of the edict tag_matrix has done this already, with the same fields. (A chain that is a circle ends at
    // any of its edicts, but does all of them.)
    let done = tagindex.wrapping_sub(1) >= 0 && matches!(placed.code, 0 | 4 | 5) && !(*model).animscenes.is_null();
    if !done || on(env().developer_extra) {
        update_animation(vm, ed, model);
    }
    let local = extended(ed, model, tagindex);
    let [forward, left, up, offset] = columns(&local.matrix);
    *global!(vm, gettaginfo_parent) = local.parent as f32;
    let name = if local.name.is_null() { 0 } else { (env().set_tempstring)(prog, local.name, CStr::from_ptr(local.name).count_bytes()) };
    *global!(vm, gettaginfo_name).cast::<c_int>() = name;
    set3(global!(vm, gettaginfo_forward), forward);
    set3(global!(vm, gettaginfo_right), left.map(|x| -x));
    set3(global!(vm, gettaginfo_up), up);
    set3(global!(vm, gettaginfo_offset), offset);

    let n = vm.num_for(ed);
    match placed.code {
        1 => warning!(vm, c"gettagindex: can't affect world entity\n"),
        2 => warning!(vm, c"gettagindex: can't affect free entity\n"),
        3 => (env().dprintf)(c"CL_GetTagMatrix(entity #%i): null or non-precached model\n".as_ptr(), n),
        4 => (env().dprintf)(c"CL_GetTagMatrix(entity #%i): model has no tag with requested index %i\n".as_ptr(), n, tagindex),
        5 => (env().dprintf)(c"CL_GetTagMatrix(entity #%i): runaway loop at attachment chain\n".as_ptr(), n),
        _ => {}
    }
}
