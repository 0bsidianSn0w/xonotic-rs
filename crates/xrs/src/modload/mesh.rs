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

//! What the loaders do with a finished mesh: base pose, bounding box, and the texture vectors of morph frames.

use super::matrix::{concat, from_bonepose7s, invert_simple, rows, M34};
use super::{alloc, c_short, total, Loaded};
use crate::meshbuild::normals::{xrs_mod_buildnormals, xrs_mod_buildtexturevectorsfromnormals};
use crate::sys::{frameblend_s, model_s, texvecvertex_s};
use crate::v4::c_int;
use core::ptr::{null, null_mut};

/// MAX_FRAMEBLENDS of engine/client.h
const MAX_FRAMEBLENDS: usize = 8;

/// one frame at full weight
fn single_frame(subframe: i32) -> [frameblend_s; MAX_FRAMEBLENDS] {
    let mut blend = [frameblend_s { subframe: 0, lerp: 0.0 }; MAX_FRAMEBLENDS];
    blend[0] = frameblend_s { subframe, lerp: 1.0 };
    blend
}

/// Mod_BuildNormals over the whole mesh
///
/// # Safety
/// `m` has its vertices and valid elements
pub unsafe fn build_normals(m: *mut model_s, areaweighting: bool) {
    let s = &raw const (*m).surfmesh;
    xrs_mod_buildnormals(0, (*s).num_vertices, (*s).num_triangles, (*s).data_vertex3f, (*s).data_element3i, (*s).data_normal3f, areaweighting);
}

/// Mod_BuildTextureVectorsFromNormals over the whole mesh
///
/// # Safety
/// `m` has its vertices, normals and valid elements
pub unsafe fn build_texture_vectors(m: *mut model_s, areaweighting: bool) {
    let s = &raw const (*m).surfmesh;
    xrs_mod_buildtexturevectorsfromnormals(
        0, (*s).num_vertices, (*s).num_triangles, (*s).data_vertex3f, (*s).data_texcoordtexture2f, (*s).data_normal3f,
        (*s).data_element3i, (*s).data_svector3f, (*s).data_tvector3f, areaweighting,
    );
}

/// `data_element3s`, if there is one, from `data_element3i`
///
/// # Safety
/// `m` has its elements
pub unsafe fn copy_elements(m: *mut model_s) {
    let s = &raw const (*m).surfmesh;
    if !(*s).data_element3s.is_null() {
        for i in 0..(*s).num_triangles.max(0) as usize * 3 {
            *(*s).data_element3s.add(i) = *(*s).data_element3i.add(i) as u16;
        }
    }
}

/// Mod_BuildBaseBonePoses: the inverses of the bones' matrices in pose 0
///
/// # Safety
/// `m` has its bones (parents first) and poses
pub unsafe fn build_base_poses(m: *mut model_s) {
    let poses = (*m).data_poses7s as *const [i16; 7];
    let scale = (*m).num_posescale;
    base_poses(m, |i| from_bonepose7s(scale, &*poses.add(i)));
}

/// the inverses of the bones' matrices, from the matrix of each relative to its parent
///
/// # Safety
/// `m` has its bones, parents first, and room in data_baseboneposeinverse
pub unsafe fn base_poses(m: *mut model_s, pose: impl Fn(usize) -> super::matrix::M4) {
    let mut base = Vec::with_capacity((*m).num_bones.max(0) as usize);
    let inverse = (*m).data_baseboneposeinverse as *mut M34;
    for i in 0..(*m).num_bones.max(0) as usize {
        let mut bone = pose(i);
        if let Ok(parent) = usize::try_from((*(*m).data_bones.add(i)).parent) {
            bone = concat(&base[parent], &bone);
        }
        base.push(bone);
        *inverse.add(i) = rows(&invert_simple(&bone));
    }
}

/// the bones' matrices from their matrices relative to their parents (R_ConcatTransforms)
///
/// # Safety
/// `m` has its bones, parents first
pub unsafe fn concat_bones(m: *const model_s, mut poses: Vec<M34>) -> Vec<M34> {
    for i in 0..poses.len() {
        if let Ok(parent) = usize::try_from((*(*m).data_bones.add(i)).parent) {
            poses[i] = super::matrix::concat_transforms(&poses[parent], &poses[i]);
        }
    }
    poses
}

/// what a bounding box is made from
#[derive(Default)]
struct Bounds {
    mins: [f32; 3],
    maxs: [f32; 3],
    /// squared, around the z axis and around the origin
    yawradius: f32,
    radius: f32,
}

impl Bounds {
    /// comparisons as in the C: a NaN changes nothing, except in the very first vertex
    fn add(&mut self, vertices: &[[f32; 3]]) {
        // in locals, or they are stored for every vertex
        let (mut mins, mut maxs, mut yawradius, mut radius) = (self.mins, self.maxs, self.yawradius, self.radius);
        for v in vertices {
            for k in 0..3 {
                mins[k] = if mins[k] > v[k] { v[k] } else { mins[k] };
                maxs[k] = if maxs[k] < v[k] { v[k] } else { maxs[k] };
            }
            let dist = v[0] * v[0] + v[1] * v[1];
            yawradius = if yawradius < dist { dist } else { yawradius };
            let dist = dist + v[2] * v[2];
            radius = if radius < dist { dist } else { radius };
        }
        *self = Bounds { mins, maxs, yawradius, radius };
    }
}

/// Mod_Alias_CalculateBoundingBox: the boxes and radius around all frames. Returns whether the frames differ.
///
/// # Safety
/// `m` is loaded as far as its AnimateVertices needs
pub unsafe fn calculate_bounding_box(m: *mut model_s) -> bool {
    let num_vertices = (*m).surfmesh.num_vertices.max(0) as usize;
    let mut bounds = Bounds::default();
    let mut animated = false;
    if let Some(animate) = (*m).AnimateVertices {
        // the first frame, to compare the others with, and the current one (zeroed, as AnimateVertices may refuse)
        let mut buffer: Vec<[f32; 3]> = vec![[0.0; 3]; num_vertices * 2];
        let (first, current) = buffer.split_at_mut(num_vertices);
        for frame in 0..(*m).num_poses {
            let vertices = if frame == 0 { &mut *first } else { &mut *current };
            animate(m, single_frame(frame).as_ptr(), null(), vertices.as_mut_ptr() as *mut f32, null_mut(), null_mut(), null_mut());
            if frame == 0 {
                if let Some(v) = first.first() {
                    (bounds.mins, bounds.maxs) = (*v, *v);
                }
                bounds.add(first);
            } else {
                animated = animated || !same_bytes(first, current);
                bounds.add(current);
            }
        }
    } else if num_vertices > 0 {
        let vertices = core::slice::from_raw_parts((*m).surfmesh.data_vertex3f as *const [f32; 3], num_vertices);
        (bounds.mins, bounds.maxs) = (vertices[0], vertices[0]);
        bounds.add(vertices);
    }
    let radius = (bounds.radius as f64).sqrt() as f32;
    let yawradius = (bounds.yawradius as f64).sqrt() as f32;
    set_bounds(m, bounds.mins, bounds.maxs, yawradius, radius);
    animated
}

/// memcmp: floats that are equal but differ in bits (0 and -0) count as different
fn same_bytes(a: &[[f32; 3]], b: &[[f32; 3]]) -> bool {
    // SAFETY: floats are plain bytes
    unsafe { a.align_to::<u8>().1 == b.align_to::<u8>().1 }
}

/// the three boxes and the radius of a model
///
/// # Safety
/// `m` valid
pub unsafe fn set_bounds(m: *mut model_s, mins: [f32; 3], maxs: [f32; 3], yawradius: f32, radius: f32) {
    (*m).normalmins = mins;
    (*m).normalmaxs = maxs;
    (*m).yawmins = [-yawradius, -yawradius, mins[2]];
    (*m).yawmaxs = [yawradius, yawradius, maxs[2]];
    (*m).rotatedmins = [-radius; 3];
    (*m).rotatedmaxs = [radius; 3];
    (*m).radius = radius;
    (*m).radius2 = radius * radius;
}

/// Mod_Alias_MorphMesh_CompileFrames: allocates the vertex arrays, computes the texture vectors of every frame and
/// keeps them as bytes, and leaves frame 0 in the arrays.
///
/// # Safety
/// `m` a morph model with its frames, texcoords and valid elements
pub unsafe fn compile_morph_frames(m: *mut model_s, areaweighting: bool) -> Option<()> {
    let s = &raw mut (*m).surfmesh;
    let (n, frames) = ((*s).num_vertices, (*s).num_morphframes);
    let texvecs = super::product(n, frames)?;
    let mut data = super::Pieces(alloc(total(&[(n, 48), (texvecs, size_of::<texvecvertex_s>())])?));
    (*s).data_vertex3f = data.take::<[f32; 3]>(n) as *mut f32;
    (*s).data_svector3f = data.take::<[f32; 3]>(n) as *mut f32;
    (*s).data_tvector3f = data.take::<[f32; 3]>(n) as *mut f32;
    (*s).data_normal3f = data.take::<[f32; 3]>(n) as *mut f32;
    (*s).data_morphtexvecvertex = data.take(texvecs);
    let animate = (*m).AnimateVertices?;
    // from the last frame to the first, which stays in the arrays: it is what the renderer expects there
    for i in (0..frames).rev() {
        animate(m, single_frame(i).as_ptr(), null(), (*s).data_vertex3f, (*s).data_normal3f, null_mut(), null_mut());
        build_texture_vectors(m, areaweighting);
        let svectors = super::slice_mut((*s).data_svector3f as *mut [f32; 3], n);
        let tvectors = super::slice_mut((*s).data_tvector3f as *mut [f32; 3], n);
        let out = super::slice_mut((*s).data_morphtexvecvertex.wrapping_add(i as usize * n as usize), n);
        for ((o, sv), tv) in out.iter_mut().zip(svectors).zip(tvectors) {
            o.svec = sv.map(|f| c_int(f * 127.0) as i8);
            o.tvec = tv.map(|f| c_int(f * 127.0) as i8);
        }
    }
    Some(())
}

/// num_posescale and its inverse, for origins as shorts
///
/// # Safety
/// `m` valid
pub unsafe fn set_posescale(m: *mut model_s, biggestorigin: f32, never_zero: bool) {
    let mut scale = biggestorigin / 32767.0;
    if never_zero && scale == 0.0 {
        scale = 1.0;
    }
    (*m).num_posescale = scale;
    (*m).num_poseinvscale = 1.0 / scale;
}

/// a pose from an origin and a unit quaternion
#[inline(always)]
pub fn pose7s(origin: [f32; 3], invscale: f32, quat: [f32; 4]) -> [i16; 7] {
    let o = origin.map(|v| c_short(v * invscale));
    let q = quat.map(|v| c_short(v * 32767.0));
    [o[0], o[1], o[2], q[0], q[1], q[2], q[3]]
}

/// one bone of a pose in DPM and ZYM files: 12 big endian floats
pub type FilePose = [f32; 12];

/// The poses of DPM and ZYM files: matrices that may be scaled. `pose(frame, bone)` reads one; frame 0 is used for
/// the scale of the model (from its root bone, for old models) and returned as matrices.
///
/// # Safety
/// `m` has num_poses, its bones (at least one), and room in data_poses7s
pub unsafe fn load_matrix_poses(m: *mut model_s, pose: impl Fn(usize, usize) -> FilePose) -> Vec<M34> {
    let (num_poses, num_bones) = ((*m).num_poses as usize, (*m).num_bones as usize);
    let split = |p: &FilePose| -> M34 { [[p[0], p[1], p[2], p[3]], [p[4], p[5], p[6], p[7]], [p[8], p[9], p[10], p[11]]] };
    let base: Vec<M34> = (0..num_bones).map(|j| split(&pose(0, j))).collect();
    let r = base[0][0];
    let modelscale = ((r[0] * r[0] + r[1] * r[1] + r[2] * r[2]) as f64).sqrt() as f32;
    let mut biggest = 0.0f32;
    for i in 0..num_poses {
        for j in 0..num_bones {
            for v in pose(i, j) {
                biggest = super::cmax(biggest, v.abs());
            }
        }
    }
    set_posescale(m, biggest, false);
    let out = (*m).data_poses7s as *mut [i16; 7];
    for i in 0..num_poses {
        for j in 0..num_bones {
            let mut p = split(&pose(i, j));
            // child bones are scaled like the root
            if (*(*m).data_bones.add(j)).parent >= 0 {
                p.iter_mut().for_each(|r| r[3] *= modelscale);
            }
            p.iter_mut().for_each(|r| super::matrix::normalize(&mut r[..3]));
            *out.add(i * num_bones + j) = super::matrix::to_bonepose7s(&p, (*m).num_poseinvscale);
        }
    }
    base
}

/// the last steps every skeletal model file without normals of its own needs
///
/// # Safety
/// `m` has everything but texture vectors and bounds
pub unsafe fn finish_skeletal(m: *mut model_s, areaweighting: bool) -> Loaded {
    build_texture_vectors(m, areaweighting);
    (*m).surfmesh.isanimated = calculate_bounding_box(m);
    Some(true)
}

/// a matrix times `v`, plus `w` times its translation
#[inline(always)]
pub fn transform(v: [f32; 3], w: f32, m: &M34) -> [f32; 3] {
    core::array::from_fn(|i| v[0] * m[i][0] + v[1] * m[i][1] + v[2] * m[i][2] + w * m[i][3])
}
