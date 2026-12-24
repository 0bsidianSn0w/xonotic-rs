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

//! Skeleton objects (FTE_CSQC_SKELETONOBJECTS): the bones of a model as matrices that the program can change, and frames
//! by name. Skeletons and bones are numbered from 1.

use super::vm::*;
use crate::matrix::Matrix4x4;
use crate::skelbuild::xrs_skel_build;
use crate::sys::{animscene_t, frameblend_t, framegroupblend_t, model_t, prvm_edict_t, skeleton_t};
use core::ffi::{c_char, c_int, CStr};

/// the skeleton whose number is in a parameter
#[inline(always)]
unsafe fn skeleton(vm: Vm, ofs: usize) -> Option<*mut skeleton_t> {
    let index = vm.float_int(ofs).wrapping_sub(1);
    if index < 0 || index as usize >= MAX_EDICTS {
        return None;
    }
    let s = *(&raw const (*vm.0).skeletons).cast::<*mut skeleton_t>().add(index as usize);
    (!s.is_null()).then_some(s)
}

/// the bone whose number is in a parameter
#[inline(always)]
unsafe fn bone(vm: Vm, ofs: usize, s: *const skeleton_t) -> Option<usize> {
    let index = vm.float_int(ofs).wrapping_sub(1);
    (index >= 0 && index < (*(*s).model).num_bones).then_some(index as usize)
}

/// the matrix of a bone relative to its parent
#[inline(always)]
unsafe fn relative(s: *const skeleton_t, bone: usize) -> *mut Matrix4x4 {
    (*s).relativetransforms.cast::<Matrix4x4>().add(bone)
}

/// the bones from one parameter to the next that all of `models` have. (The C subtracts 1 before it cuts to an int.)
#[inline(always)]
unsafe fn bones(vm: Vm, first: usize, last: usize, models: &[*const model_t]) -> core::ops::Range<usize> {
    let first = float_to_int(vm.float(first) - 1.0).max(0);
    let last = models.iter().fold(float_to_int(vm.float(last) - 1.0), |last, &m| last.min((*m).num_bones - 1));
    // (no overflow: a model has less than 2^31 bones)
    first as usize..(last + 1).max(0) as usize
}

/// #264 float(float skel, entity ent, float modlindex, float retainfrac, float firstbone, float lastbone) skel_build
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_skel_build(prog: *mut Prog) {
    let vm = Vm(prog);
    let ed = edict!(vm, vm.int(PARM1));
    build(vm, ed, model_by_index(vm.float_int(PARM2)), |blend, groups, model| (env().frameblend)(blend, groups, model, (*env().cl).time));
}

/// skel_build for any program: `frameblend` is VM_FrameBlendFromFrameGroupBlend at the program's time
#[inline(always)]
pub(crate) unsafe fn build(vm: Vm, ed: *mut prvm_edict_t, model: *mut model_t, frameblend: impl FnOnce(*mut frameblend_t, *const framegroupblend_t, *const model_t)) {
    let retain = vm.float(PARM3);
    let number = vm.float_int(PARM0);
    let found = skeleton(vm, PARM0);
    let range = found.filter(|_| !model.is_null()).map(|s| (s, bones(vm, PARM4, PARM5, &[model, (*s).model])));
    vm.return_float(0.0);
    // (the C crashes without a model)
    let Some((s, bones)) = range else { return };
    let mut blend = [frameblend_t { subframe: 0, lerp: 0.0 }; 8];
    frameblend(blend.as_mut_ptr(), framegroupblend(vm, ed).as_ptr(), model);
    let count = blend.iter().position(|b| b.lerp == 0.0).unwrap_or(blend.len());
    let m = &*model;
    xrs_skel_build((*s).relativetransforms, bones.start as c_int, bones.end as c_int - 1, m.data_poses7s, m.num_poses, m.num_bones, m.num_posescale, blend.as_ptr(), count as c_int, retain);
    vm.return_float(number as f32);
}

/// a matrix (none is all 0) to v_forward, v_right, v_up and the return value
#[inline(always)]
unsafe fn return_matrix(vm: Vm, m: Option<Matrix4x4>) {
    let origin = match m {
        Some(m) => vm.set_directions(&m),
        None => {
            set3(global!(vm, v_forward), [0.0; 3]);
            set3(global!(vm, v_right), [0.0; 3]);
            set3(global!(vm, v_up), [0.0; 3]);
            [0.0; 3]
        }
    };
    vm.return_vector(origin);
}

/// #269 vector(float skel, float bonenum) skel_get_bonerel: relative to its parent
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_skel_get_bonerel(prog: *mut Prog) {
    let vm = Vm(prog);
    let m = skeleton(vm, PARM0).and_then(|s| Some(*relative(s, bone(vm, PARM1, s)?)));
    return_matrix(vm, m);
}

/// #270 vector(float skel, float bonenum) skel_get_boneabs: in the model
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_skel_get_boneabs(prog: *mut Prog) {
    let vm = Vm(prog);
    let m = skeleton(vm, PARM0).and_then(|s| {
        let bone = bone(vm, PARM1, s)?;
        let bones = (*(*s).model).data_bones;
        let mut m = *relative(s, bone);
        let mut parent = (*bones.add(bone)).parent;
        while parent >= 0 {
            m = (*relative(s, parent as usize)).concat(&m);
            parent = (*bones.add(parent as usize)).parent;
        }
        Some(m)
    });
    return_matrix(vm, m);
}

/// #271 void(float skel, float bonenum, vector org) skel_set_bone
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_skel_set_bone(prog: *mut Prog) {
    let vm = Vm(prog);
    let Some(s) = skeleton(vm, PARM0) else { return };
    let Some(bone) = bone(vm, PARM1, s) else { return };
    *relative(s, bone) = from_columns(vm.directions(), vm.vector(PARM2));
}

/// #272 void(float skel, float bonenum, vector org) skel_mul_bone
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_skel_mul_bone(prog: *mut Prog) {
    let vm = Vm(prog);
    let Some(s) = skeleton(vm, PARM0) else { return };
    let Some(bone) = bone(vm, PARM1, s) else { return };
    let m = relative(s, bone);
    *m = from_columns(vm.directions(), vm.vector(PARM2)).concat(&*m);
}

/// #273 void(float skel, float startbone, float endbone, vector org) skel_mul_bones
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_skel_mul_bones(prog: *mut Prog) {
    let vm = Vm(prog);
    let Some(s) = skeleton(vm, PARM0) else { return };
    let by = from_columns(vm.directions(), vm.vector(PARM3));
    for bone in bones(vm, PARM1, PARM2, &[(*s).model]) {
        let m = relative(s, bone);
        *m = by.concat(&*m);
    }
}

/// the frames of a model; none if there is no model or it isn't animated
#[inline(always)]
unsafe fn scenes<'a>(model: *const model_t) -> &'a [animscene_t] {
    if model.is_null() || (*model).animscenes.is_null() || (*model).numframes <= 0 {
        &[]
    } else {
        core::slice::from_raw_parts((*model).animscenes, (*model).numframes as usize)
    }
}

/// #276 float(float modlindex, string framename) frameforname: from 0, -1 if there is none
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_frameforname(prog: *mut Prog) {
    let vm = Vm(prog);
    let model = model_by_index(vm.float_int(PARM0));
    vm.return_float(frame_named(model, vm.string(PARM1)));
}

/// the number of a frame, -1 if there is none
#[inline(always)]
pub(crate) unsafe fn frame_named(model: *const model_t, name: *const c_char) -> f32 {
    let name = CStr::from_ptr(name).to_bytes();
    let matches = |s: &animscene_t| {
        // strcasecmp
        let own = &*(&raw const s.name).cast::<[u8; 32]>();
        name.len() < own.len() && own[name.len()] == 0 && own[..name.len()].eq_ignore_ascii_case(name)
    };
    scenes(model).iter().position(matches).map_or(-1.0, |i| i as f32)
}
