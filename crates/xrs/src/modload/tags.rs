// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Tags and bones, as game code asks for them (gettaginfo, setattachment, view weapons): Mod_Alias_GetTagMatrix,
//! Mod_Alias_GetExtendedTagInfoForIndex and Mod_Alias_GetTagIndexForName.

use super::matrix::{concat, from_bonepose7s, M4};
use crate::skelbuild::normalize3;
use crate::sys::{frameblend_s, matrix4x4_s, model_s, skeleton_s};
use core::ffi::{c_char, c_int};

const MAX_FRAMEBLENDS: usize = 8;
const IDENTITY_POSE: [i16; 7] = [0, 0, 0, 0, 0, 0, 32767];

/// the frames to blend: those before the first without weight
unsafe fn blends<'a>(frameblend: *const frameblend_s) -> impl Iterator<Item = &'a frameblend_s> {
    core::slice::from_raw_parts(frameblend, MAX_FRAMEBLENDS).iter().take_while(|b| b.lerp > 0.0)
}

/// The matrix of `bone` relative to its parent in pose `subframe`. A pose the model doesn't have is the identity (the
/// C reads past the poses).
#[inline(always)]
unsafe fn pose(m: *const model_s, subframe: i32, bone: usize) -> M4 {
    if subframe < 0 || subframe >= (*m).num_poses {
        return from_bonepose7s((*m).num_posescale, &IDENTITY_POSE);
    }
    let i = subframe as usize * (*m).num_bones as usize + bone;
    from_bonepose7s((*m).num_posescale, &*((*m).data_poses7s as *const [i16; 7]).add(i))
}

/// Matrix4x4_Accumulate, in double as there
#[inline(always)]
fn accumulate(out: &mut M4, m: &M4, weight: f32) {
    for (o, v) in out.as_flattened_mut().iter_mut().zip(m.as_flattened()) {
        *o = (*o as f64 + *v as f64 * weight as f64) as f32;
    }
}

/// one tag of an MD3 model, blended. A frame the model doesn't have counts as frame 0.
unsafe fn tag_matrix(m: *const model_s, frameblend: *const frameblend_s, tag: usize) -> M4 {
    let mut t = [0.0f32; 12];
    for b in blends(frameblend) {
        let frame = if b.subframe < 0 || b.subframe >= (*m).num_tagframes { 0 } else { b.subframe as usize };
        let input = &(*(*m).data_tags.add(frame * (*m).num_tags as usize + tag)).matrixgl;
        for (t, i) in t.iter_mut().zip(input) {
            *t += i * b.lerp;
        }
    }
    // Matrix4x4_FromArray12FloatGL
    [[t[0], t[3], t[6], t[9]], [t[1], t[4], t[7], t[10]], [t[2], t[5], t[8], t[11]], [0.0, 0.0, 0.0, 1.0]]
}

/// the bone's or tag's number, if it is below `count`
fn index(i: c_int, count: c_int) -> Option<usize> {
    (0..count).contains(&i).then_some(i as usize)
}

/// the bones of a skeleton object: their matrices and number. None without matrices.
unsafe fn skeleton_bones(skeleton: *const skeleton_s) -> Option<(*const M4, c_int)> {
    if skeleton.is_null() || (*skeleton).relativetransforms.is_null() {
        return None;
    }
    let model = (*skeleton).model;
    let count = if model.is_null() { 0 } else { (*model).num_bones };
    Some(((*skeleton).relativetransforms as *const M4, count))
}

/// the matrix of a tag or bone in model space; None if there is no such
unsafe fn model_matrix(m: *const model_s, frameblend: *const frameblend_s, skeleton: *const skeleton_s, tagindex: c_int) -> Option<M4> {
    let parent = |bone: usize| usize::try_from((*(*m).data_bones.add(bone)).parent).ok();
    if let Some((relative, count)) = skeleton_bones(skeleton) {
        let mut bone = index(tagindex, count)?;
        let mut out = *relative.add(bone);
        // parents come first, so they are in the skeleton too; but the bones are those of this model
        while let Some(p) = index(bone as c_int, (*m).num_bones).and_then(parent) {
            out = concat(&*relative.add(p), &out);
            bone = p;
        }
        Some(out)
    } else if (*m).num_bones != 0 {
        let tag = index(tagindex, (*m).num_bones)?;
        let mut out = [[0.0; 4]; 4];
        for b in blends(frameblend) {
            let mut matrix = pose(m, b.subframe, tag);
            let mut bone = tag;
            while let Some(p) = parent(bone) {
                matrix = concat(&pose(m, b.subframe, p), &matrix);
                bone = p;
            }
            accumulate(&mut out, &matrix, b.lerp);
        }
        Some(out)
    } else if (*m).num_tags != 0 {
        Some(tag_matrix(m, frameblend, index(tagindex, (*m).num_tags)?))
    } else {
        Some(super::matrix::IDENTITY)
    }
}

/// Mod_Alias_GetTagMatrix: 0, or 4 for a tag that doesn't exist (the identity matrix)
///
/// # Safety
/// A loaded alias model, MAX_FRAMEBLENDS blends, a skeleton or null, and a matrix to write.
#[no_mangle]
pub unsafe extern "C" fn xrs_modload_tagmatrix(
    m: *const model_s,
    frameblend: *const frameblend_s,
    skeleton: *const skeleton_s,
    tagindex: c_int,
    outmatrix: *mut matrix4x4_s,
    supporttagscale: bool,
) -> c_int {
    let out = &mut *(outmatrix as *mut M4);
    let Some(matrix) = model_matrix(m, frameblend, skeleton, tagindex) else {
        *out = super::matrix::IDENTITY;
        return 4;
    };
    *out = matrix;
    if !supporttagscale {
        if let Some((rows, _)) = out.split_first_chunk_mut::<3>() {
            normalize3(rows);
        }
    }
    0
}

/// Mod_Alias_GetExtendedTagInfoForIndex: 0, 1 for a tag that doesn't exist, 2 for a model without tags
///
/// # Safety
/// as xrs_modload_tagmatrix, and all outputs writable
#[no_mangle]
pub unsafe extern "C" fn xrs_modload_extendedtaginfo(
    m: *const model_s,
    frameblend: *const frameblend_s,
    skeleton: *const skeleton_s,
    tagindex: c_int,
    parentindex: *mut c_int,
    tagname: *mut *const c_char,
    localmatrix: *mut matrix4x4_s,
) -> c_int {
    let out = localmatrix as *mut M4;
    let set_bone = |model: *const model_s, i: usize| {
        let bone = (*model).data_bones.add(i);
        *parentindex = (*bone).parent;
        *tagname = &raw const (*bone).name as *const c_char;
    };
    if let Some((relative, count)) = skeleton_bones(skeleton) {
        let Some(i) = index(tagindex, count) else { return 1 };
        set_bone((*skeleton).model, i);
        *out = *relative.add(i);
    } else if (*m).num_bones != 0 {
        let Some(i) = index(tagindex, (*m).num_bones) else { return 1 };
        set_bone(m, i);
        let mut matrix = [[0.0; 4]; 4];
        for b in blends(frameblend) {
            accumulate(&mut matrix, &pose(m, b.subframe, i), b.lerp);
        }
        *out = matrix;
    } else if (*m).num_tags != 0 {
        let Some(i) = index(tagindex, (*m).num_tags) else { return 1 };
        *parentindex = -1;
        *tagname = &raw const (*(*m).data_tags.add(i)).name as *const c_char;
        *out = tag_matrix(m, frameblend, i);
    } else {
        return 2;
    }
    0
}

/// Mod_Alias_GetTagIndexForName: the number of the bone or tag from 1, or 0. Upper and lower case are the same. (The C
/// looks through a few names itself, for which this prepares too much.)
///
/// # Safety
/// a loaded alias model and a C string
#[no_mangle]
pub unsafe extern "C" fn xrs_modload_tagindexforname(m: *const model_s, tagname: *const c_char) -> c_int {
    let (bones, tags) = ((*m).num_bones.max(0) as usize, (*m).num_tags.max(0) as usize);
    let bone = |i: usize| &raw const (*(*m).data_bones.add(i)).name as *const c_char;
    let tag = |i: usize| &raw const (*(*m).data_tags.add(i)).name as *const c_char;
    // The name in lower case, and which bytes of an array of 64 count: those up to the end of the name.
    let (mut wanted, mut used) = ([[0u8; 16]; 4], [[0u8; 16]; 4]);
    let mut len = 0;
    loop {
        // no name in a model is as long
        if len == 64 {
            return 0;
        }
        let c = *tagname.add(len) as u8;
        (wanted[len / 16][len % 16], used[len / 16][len % 16]) = (c.to_ascii_lowercase(), 0xff);
        len += 1;
        if c == 0 {
            break;
        }
    }
    let parts = len.div_ceil(16);
    // 16 bytes at a time: the first ones nearly always decide
    let is = |name: *const c_char| {
        let name = &*(name as *const [[u8; 16]; 4]);
        name[..parts].iter().zip(&wanted).zip(&used).all(|((n, w), u)| {
            let lower = u128::from_ne_bytes(n.map(|c| c.to_ascii_lowercase()));
            (lower ^ u128::from_ne_bytes(*w)) & u128::from_ne_bytes(*u) == 0
        })
    };
    (0..bones).position(|i| is(bone(i))).or_else(|| (0..tags).position(|i| is(tag(i)))).map_or(0, |i| i as c_int + 1)
}
