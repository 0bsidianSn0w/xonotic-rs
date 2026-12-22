// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c, engine/mathlib.c (R_ConcatTransforms) and
// engine/mod_skeletal_animatevertices_generic.c and _sse.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Skeletal animation: Mod_Skeletal_BuildTransforms, and one function for both Mod_Skeletal_AnimateVertices_SSE
//! and _Generic. Those two differ in matrix layout only: written out per float, both are the same products summed
//! in the same order (the tests check this one against each).

use super::{v4::V4, MAX_FRAMEBLENDS};
use crate::sys::{aliasbone_s, blendweights_s, cvar_s, frameblend_s, matrix4x4_s, model_s, skeleton_s, surfmesh_s};
use core::ffi::c_void;

extern "C" {
    /// scratch memory of model_alias.c, kept between calls
    fn Mod_Skeletal_AnimateVertices_AllocBuffers(nbytes: usize) -> *mut c_void;
    static r_skeletal_debugbone: cvar_s;
    static r_skeletal_debugbonecomponent: cvar_s;
    static r_skeletal_debugbonevalue: cvar_s;
    static r_skeletal_debugtranslatex: cvar_s;
    static r_skeletal_debugtranslatey: cvar_s;
    static r_skeletal_debugtranslatez: cvar_s;
}

const _: () = assert!(core::mem::size_of::<matrix4x4_s>() == 64 && core::mem::size_of::<blendweights_s>() == 8);

/// three rows of a 3x4 matrix, translation in lane 3
type Rows = [V4; 3];

/// R_ConcatTransforms: `a` * `b`
#[inline(always)]
fn concat(a: &Rows, b: &Rows) -> Rows {
    a.map(|r| r.lane::<0>() * b[0] + r.lane::<1>() * b[1] + r.lane::<2>() * b[2] + r.only_w())
}

#[inline(always)]
unsafe fn load_rows(p: *const f32) -> Rows {
    [V4::load(p), V4::load(p.add(4)), V4::load(p.add(8))]
}

#[inline(always)]
unsafe fn store_rows(m: &Rows, p: *mut f32) {
    m[0].store(p);
    m[1].store(p.add(4));
    m[2].store(p.add(8));
}

/// one frame of the blend: its poses (7 shorts per bone: translation, quaternion) and weight
#[derive(Clone, Copy)]
struct Frame {
    poses: *const i16,
    /// shorts from one bone to the next
    stride: usize,
    lerp: V4,
}

/// stands in for a frame the model doesn't have
static IDENTITY_POSE: [i16; 7] = [0, 0, 0, 0, 0, 0, 32767];

impl Frame {
    /// `num_poses` * `num_bones` poses at data_poses7s
    unsafe fn new(model: &model_s, f: &frameblend_s) -> Frame {
        let lerp = V4::splat(f.lerp);
        if f.subframe >= 0 && f.subframe < model.num_poses {
            Frame { poses: model.data_poses7s.add(7 * f.subframe as usize * model.num_bones as usize), stride: 7, lerp }
        } else {
            Frame { poses: IDENTITY_POSE.as_ptr(), stride: 0, lerp }
        }
    }

    /// the poses of four bones: ([tx, ty, tz], [qx, qy, qz, qw]), one bone per lane
    #[inline(always)]
    unsafe fn load(&self, bones: [usize; 4]) -> ([V4; 3], [V4; 4]) {
        let p = bones.map(|b| self.poses.add(b * self.stride));
        // two overlapping loads of four shorts, to stay inside the seven
        let [tx, ty, tz, _] = V4::transpose(V4::load_i16(p[0]), V4::load_i16(p[1]), V4::load_i16(p[2]), V4::load_i16(p[3]));
        let q = V4::transpose(V4::load_i16(p[0].add(3)), V4::load_i16(p[1].add(3)), V4::load_i16(p[2].add(3)), V4::load_i16(p[3].add(3)));
        ([tx, ty, tz], q)
    }
}

/// Blends the poses of four bones as dual quaternions and returns their 12 matrix elements (row by row), one bone
/// per lane.
#[inline(always)]
unsafe fn blend_poses(frames: &[Frame], bones: [usize; 4], posescale: V4) -> [V4; 12] {
    let ([tx, ty, tz], q) = frames[0].load(bones);
    let [mut rx, mut ry, mut rz, mut rw] = q.map(|v| v * frames[0].lerp);
    let mut dx = tx * rw + ty * rz - tz * ry;
    let mut dy = tx.neg() * rz + ty * rw + tz * rx;
    let mut dz = tx * ry - ty * rx + tz * rw;
    let mut dw = tx.neg() * rx - ty * ry - tz * rz;
    for f in &frames[1..] {
        let ([tx, ty, tz], [qx, qy, qz, qw]) = f.load(bones);
        // take the shorter way round
        let lerp = f.lerp.neg_where_negative(rx * qx + ry * qy + rz * qz + rw * qw);
        let [qx, qy, qz, qw] = [qx * lerp, qy * lerp, qz * lerp, qw * lerp];
        rx = rx + qx;
        ry = ry + qy;
        rz = rz + qz;
        rw = rw + qw;
        dx = dx + (tx * qw + ty * qz - tz * qy);
        dy = dy + (tx.neg() * qz + ty * qw + tz * qx);
        dz = dz + (tx * qy - ty * qx + tz * qw);
        dw = dw + (tx.neg() * qx - ty * qy - tz * qz);
    }
    // generate a matrix from the dual quaternion, implicitly normalizing it in the process
    let scale = (rx * rx + ry * ry + rz * rz + rw * rw).recip();
    let [sx, sy, sz, sw] = [rx * scale, ry * scale, rz * scale, rw * scale];
    let two = V4::splat(2.0);
    [
        sw * rw + sx * rx - sy * ry - sz * rz,
        two * (sx * ry - sw * rz),
        two * (sx * rz + sw * ry),
        posescale * (dx * sw - dy * sz + dz * sy - dw * sx),
        two * (sx * ry + sw * rz),
        sw * rw + sy * ry - sx * rx - sz * rz,
        two * (sy * rz - sw * rx),
        posescale * (dx * sz + dy * sw - dz * sx - dw * sy),
        two * (sx * rz - sw * ry),
        two * (sy * rz + sw * rx),
        sw * rw + sz * rz - sx * rx - sy * ry,
        posescale * (dy * sx + dz * sw - dx * sy - dw * sz),
    ]
}

/// Where the bones go: `bonepose` gets 12 floats per bone (rows), `relative` 12 (rows) or, with COLUMNS, 16 (the
/// four columns, lane 3 unused).
struct Bones<const COLUMNS: bool> {
    bones: *const aliasbone_s,
    inverse: *const f32,
    bonepose: *mut f32,
    relative: *mut f32,
}

impl<const COLUMNS: bool> Bones<COLUMNS> {
    /// Finishes bone `i` from its matrix `m` relative to its parent. Bones come in order, parents first (the
    /// loaders check parent < i; a bone that breaks this counts as a root instead of using a stale matrix).
    #[inline(always)]
    unsafe fn finish(&self, i: usize, m: Rows) {
        let parent = (*self.bones.add(i)).parent;
        let b = if parent >= 0 && (parent as usize) < i { concat(&load_rows(self.bonepose.add(12 * parent as usize)), &m) } else { m };
        store_rows(&b, self.bonepose.add(12 * i));
        // the displacement from the base mesh, which is what weighting uses
        let r = concat(&b, &load_rows(self.inverse.add(12 * i)));
        if COLUMNS {
            let c = V4::transpose(r[0], r[1], r[2], V4::splat(0.0));
            for (k, c) in c.iter().enumerate() {
                c.store(self.relative.add(16 * i + 4 * k));
            }
        } else {
            store_rows(&r, self.relative.add(12 * i));
        }
    }
}

/// Mod_Skeletal_BuildTransforms (see `Bones` for the output layouts)
unsafe fn build<const COLUMNS: bool>(model: &model_s, frameblend: *const frameblend_s, skeleton: *const skeleton_s, bonepose: *mut f32, relative: *mut f32) {
    let num_bones = model.num_bones as usize;
    let out = Bones::<COLUMNS> { bones: model.data_bones, inverse: model.data_baseboneposeinverse, bonepose, relative };
    if !skeleton.is_null() && !(*skeleton).relativetransforms.is_null() {
        // a skeleton made for a model with fewer bones: the rest don't move
        let s = &*skeleton;
        let known = if s.model.is_null() { num_bones } else { num_bones.min((*s.model).num_bones.max(0) as usize) };
        for i in 0..known {
            out.finish(i, load_rows(s.relativetransforms.add(i) as *const f32));
        }
        for i in known..num_bones {
            out.finish(i, [V4::new([1.0, 0.0, 0.0, 0.0]), V4::new([0.0, 1.0, 0.0, 0.0]), V4::new([0.0, 0.0, 1.0, 0.0])]);
        }
        return;
    }

    let frameblend = &*(frameblend as *const [frameblend_s; MAX_FRAMEBLENDS]);
    let mut frames = [Frame::new(model, &frameblend[0]); MAX_FRAMEBLENDS];
    let mut num_frames = 1;
    while num_frames < MAX_FRAMEBLENDS && frameblend[num_frames].lerp > 0.0 {
        frames[num_frames] = Frame::new(model, &frameblend[num_frames]);
        num_frames += 1;
    }
    let frames = &frames[..num_frames];
    let posescale = V4::splat(model.num_posescale);
    let translate = [V4::splat(r_skeletal_debugtranslatex.value), V4::splat(r_skeletal_debugtranslatey.value), V4::splat(r_skeletal_debugtranslatez.value)];
    let debugbone = r_skeletal_debugbone.integer;

    let mut i = 0;
    while i < num_bones {
        let count = (num_bones - i).min(4);
        // the last group repeats its last bone in the lanes it doesn't need
        let bones = [i, i + 1.min(count - 1), i + 2.min(count - 1), i + 3.min(count - 1)];
        let mut m = blend_poses(frames, bones, posescale);
        if debugbone >= i as i32 && debugbone < (i + count) as i32 {
            // the C writes before its matrix if the component is negative
            if let Some(e) = usize::try_from(r_skeletal_debugbonecomponent.integer % 12).ok().and_then(|c| m.get_mut(c)) {
                let mut lanes = e.array();
                lanes[debugbone as usize - i] += r_skeletal_debugbonevalue.value;
                *e = V4::new(lanes);
            }
        }
        let r0 = V4::transpose(m[0], m[1], m[2], m[3] * translate[0]);
        let r1 = V4::transpose(m[4], m[5], m[6], m[7] * translate[1]);
        let r2 = V4::transpose(m[8], m[9], m[10], m[11] * translate[2]);
        for k in 0..count {
            out.finish(i + k, [r0[k], r1[k], r2[k]]);
        }
        i += count;
    }
}

/// Mod_Skeletal_BuildTransforms: the 3x4 matrix of every bone (`bonepose`, scratch memory if null) and the same
/// relative to the base pose (`boneposerelative`).
///
/// # Safety
/// `model` a loaded skeletal model, `frameblend` MAX_FRAMEBLENDS entries (may be null if `skeleton` has
/// matrices), `skeleton` null or valid, outputs 12 floats per bone (`bonepose` may be null) that don't overlap.
#[no_mangle]
pub unsafe extern "C" fn xrs_anim_build_transforms(model: *const model_s, frameblend: *const frameblend_s, skeleton: *const skeleton_s, mut bonepose: *mut f32, boneposerelative: *mut f32) {
    let model = &*model;
    if model.num_bones <= 0 {
        return;
    }
    if bonepose.is_null() {
        bonepose = Mod_Skeletal_AnimateVertices_AllocBuffers(48 * model.num_bones as usize) as *mut f32;
    }
    build::<false>(model, frameblend, skeleton, bonepose, boneposerelative);
}

/// The matrices vertices refer to, as columns: one per bone, then one per blend of up to four bones.
struct Matrices<const CHECK: bool> {
    m: *const f32,
    count: usize,
}

impl<const CHECK: bool> Matrices<CHECK> {
    /// Matrix `index`. With CHECK an index past the matrices (the C reads out of bounds) gets matrix 0, without
    /// it all indices must be good.
    #[inline(always)]
    unsafe fn get(&self, index: u16) -> [V4; 4] {
        let index = if !CHECK || (index as usize) < self.count { index as usize } else { 0 };
        let m = self.m.add(16 * index);
        [V4::load(m), V4::load(m.add(4)), V4::load(m.add(8)), V4::load(m.add(12))]
    }
}

/// the matrices of all blend combinations, after the `num_bones` bone matrices at `m`
unsafe fn blend_matrices(m: *mut f32, num_bones: usize, weights: &[blendweights_s]) {
    for (i, w) in weights.iter().enumerate() {
        let end = num_bones + i;
        // the C reads whatever is there if an index is beyond the matrices made so far
        let bone = |k: usize| {
            let b = w.index[k] as usize;
            let b = m.add(16 * if b < end { b } else { 0 }) as *const f32;
            [V4::load(b), V4::load(b.add(4)), V4::load(b.add(8)), V4::load(b.add(12))]
        };
        let factor = |k: usize| V4::splat(w.influence[k] as f32 * (1.0 / 255.0));
        let f = factor(0);
        let mut sum = bone(0).map(|c| c * f);
        for k in 1..4 {
            if w.influence[k] == 0 {
                break;
            }
            let (f, b) = (factor(k), bone(k));
            for (s, c) in sum.iter_mut().zip(b) {
                *s = *s + c * f;
            }
        }
        for (k, s) in sum.iter().enumerate() {
            s.store(m.add(16 * end + 4 * k));
        }
    }
}

/// `v` through the rotation in `m`
#[inline(always)]
fn rotate(m: &[V4; 4], v: V4) -> V4 {
    v.lane::<0>() * m[0] + v.lane::<1>() * m[1] + v.lane::<2>() * m[2]
}

/// The attribute arrays of one pass: N times (input, output), 3 floats per vertex. If POSITION the first is a
/// position (rotated and moved), all others are directions.
unsafe fn transform<const N: usize, const POSITION: bool, const CHECK: bool>(matrices: &Matrices<CHECK>, blends: &[u16], arrays: [(*const f32, *mut f32); N]) {
    let Some((&last, rest)) = blends.split_last() else { return };
    let one = |m: &[V4; 4], v: V4, k: usize| if POSITION && k == 0 { rotate(m, v) + m[3] } else { rotate(m, v) };
    // four floats are read and written per vertex, the fourth belongs to the next vertex and is replaced by it
    for (i, &b) in rest.iter().enumerate() {
        let m = matrices.get(b);
        for (k, (from, to)) in arrays.iter().enumerate() {
            one(&m, V4::load(from.add(3 * i)), k).store(to.add(3 * i));
        }
    }
    let m = matrices.get(last);
    for (k, (from, to)) in arrays.iter().enumerate() {
        let v = from.add(3 * rest.len());
        one(&m, V4::new([*v, *v.add(1), *v.add(2), 0.0]), k).store3(to.add(3 * rest.len()));
    }
}

/// Transforms the arrays whose output is not null.
unsafe fn transform_wanted<const CHECK: bool>(matrices: &Matrices<CHECK>, blends: &[u16], mesh: &surfmesh_s, [vertex3f, normal3f, svector3f, tvector3f]: [*mut f32; 4]) {
    let v = (mesh.data_vertex3f as *const f32, vertex3f);
    let n = (mesh.data_normal3f as *const f32, normal3f);
    let s = (mesh.data_svector3f as *const f32, svector3f);
    let t = (mesh.data_tvector3f as *const f32, tvector3f);
    // common combinations in one pass, so each matrix is loaded once
    match (!vertex3f.is_null(), !normal3f.is_null(), !svector3f.is_null() && !tvector3f.is_null()) {
        (true, true, true) => return transform::<4, true, CHECK>(matrices, blends, [v, n, s, t]),
        (true, true, false) => transform::<2, true, CHECK>(matrices, blends, [v, n]),
        (true, false, _) => transform::<1, true, CHECK>(matrices, blends, [v]),
        (false, true, true) => return transform::<3, false, CHECK>(matrices, blends, [n, s, t]),
        (false, true, false) => transform::<1, false, CHECK>(matrices, blends, [n]),
        (false, false, _) => {}
    }
    match (!svector3f.is_null(), !tvector3f.is_null()) {
        (true, true) => transform::<2, false, CHECK>(matrices, blends, [s, t]),
        (true, false) => transform::<1, false, CHECK>(matrices, blends, [s]),
        (false, true) => transform::<1, false, CHECK>(matrices, blends, [t]),
        (false, false) => {}
    }
}

/// Mod_Skeletal_AnimateVertices_SSE and _Generic: the animated vertex arrays that are not null.
///
/// # Safety
/// `model` a loaded skeletal model, `frameblend` and `skeleton` as for `xrs_anim_build_transforms`, outputs null or
/// 3 floats per vertex, not overlapping each other or the model's arrays.
#[no_mangle]
pub unsafe extern "C" fn xrs_anim_skeletal_vertices(model: *const model_s, frameblend: *const frameblend_s, skeleton: *const skeleton_s, vertex3f: *mut f32, normal3f: *mut f32, svector3f: *mut f32, tvector3f: *mut f32) {
    let model = &*model;
    let mesh = &model.surfmesh;
    if model.num_bones <= 0 || mesh.num_vertices <= 0 {
        return;
    }
    let num_bones = model.num_bones as usize;
    let num_blends = mesh.num_blends.max(0) as usize;
    // bone poses (12 floats each), then the matrices from the next cache line on (16 floats, a line each)
    let count = num_bones + num_blends;
    let bonepose = Mod_Skeletal_AnimateVertices_AllocBuffers(48 * num_bones + 64 + 64 * count) as *mut f32;
    let m = ((bonepose.add(12 * num_bones) as usize + 63) & !63) as *mut f32;
    build::<true>(model, frameblend, skeleton, bonepose, m);
    if num_blends > 0 {
        blend_matrices(m, num_bones, core::slice::from_raw_parts(mesh.data_blendweights, num_blends));
    }

    let blends = core::slice::from_raw_parts(mesh.blends, mesh.num_vertices as usize);
    // one vectorised pass over the indices is cheaper than checking each when it is used
    let highest = blends.iter().fold(0, |max, &b| b.max(max)) as usize;
    if highest < count {
        transform_wanted(&Matrices::<false> { m, count }, blends, mesh, [vertex3f, normal3f, svector3f, tvector3f]);
    } else {
        transform_wanted(&Matrices::<true> { m, count }, blends, mesh, [vertex3f, normal3f, svector3f, tvector3f]);
    }
}
