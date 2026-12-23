// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c and engine/model_dpmodel.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! DarkPlaces models (DPM): Mod_DARKPLACESMODEL_Load. Everything is big endian.

use super::blend::{shrink, Blends, Weights};
use super::file::{swap_header, File, Records};
use super::matrix::M34;
use super::mesh::{self, transform};
use super::{name, product, slice_mut, total, Loaded, Pieces};
use crate::sys::{model_s, modtype_t, synctype_t};
use core::ffi::{c_char, c_int};

/// dpmheader_t
const HEADER: usize = 80;

unsafe fn load(m: *mut model_s, buffer: *mut u8, bufferend: *const u8, areaweighting: bool) -> Loaded {
    let h = File::new(buffer, bufferend)?.record(0usize, HEADER)?;
    if &h.0[..16] != b"DARKPLACESMODEL\0" {
        super::xrs_modload_error(c"Mod_DARKPLACESMODEL_Load: %s is not a darkplaces model".as_ptr(), name(m));
    }
    if h.be(16) != 2 {
        super::xrs_modload_error(c"Mod_DARKPLACESMODEL_Load: only type 2 (hierarchical skeletal pose) models are currently supported (name = %s)".as_ptr(), name(m));
    }
    (*m).modeldatatypestring = c"DPM".as_ptr();
    (*m).type_ = modtype_t::mod_alias;
    (*m).synctype = synctype_t::ST_RAND;

    swap_header(buffer, 16..HEADER);
    let file = File::new(buffer, bufferend)?;
    let h = file.record(0usize, HEADER)?;
    let (num_bones, num_meshs, num_frames) = (h.ne_u32(56), h.ne_u32(60), h.ne_u32(64));
    if num_bones < 1 || num_meshs < 1 {
        super::xrs_modload_printf(c"%s has no geometry\n".as_ptr(), name(m));
        return Some(false);
    }
    if num_frames < 1 {
        super::xrs_modload_printf(c"%s has no frames\n".as_ptr(), name(m));
        return Some(false);
    }
    super::xrs_modload_setfunctions(super::ANIMATE_SKELETAL);
    // (the C also takes the bounding box of the header, but replaces it at the end)
    let skinfiles = super::load_skinfiles(m);

    let bones = file.records(h.ne_u32(68), num_bones, 40)?;
    let meshes = file.records(h.ne_u32(72), num_meshs, 56)?;
    let frames = file.records(h.ne_u32(76), num_frames, 68)?;
    (*m).num_bones = i32::try_from(num_bones).ok()?;
    (*m).num_surfaces = i32::try_from(num_meshs).ok()?;
    (*m).numframes = i32::try_from(num_frames).ok()?;
    (*m).num_poses = (*m).numframes;
    allocate(m, file, meshes)?;
    super::skin_scenes(m);

    for (i, r) in bones.iter().enumerate() {
        let bone = (*m).data_bones.add(i);
        core::ptr::copy_nonoverlapping(r.ptr(0), &raw mut (*bone).name as *mut c_char, 32);
        (*bone).flags = r.be(36);
        (*bone).parent = r.be(32);
        if (*bone).parent >= i as i32 {
            super::xrs_modload_error(c"%s bone[%i].parent >= %i".as_ptr(), name(m), i as i32, i as i32);
        }
    }
    load_geometry(m, file, meshes, frames)?;

    let s = &raw const (*m).surfmesh;
    for (i, r) in meshes.iter().enumerate() {
        let surface = (*m).data_surfaces.add(i);
        // dpm models have no named sections: the shader's name is the section's name
        super::xrs_modload_buildskins((*surface).texture, skinfiles, r.ptr(0), r.ptr(0));
        let first = (*surface).num_firsttriangle as usize * 3;
        // null stays null
        let element3s = if (*s).data_element3s.is_null() { (*s).data_element3s } else { (*s).data_element3s.add(first) };
        super::xrs_modload_validateelements((*s).data_element3i.wrapping_add(first), element3s, (*surface).num_triangles, (*surface).num_firstvertex, (*surface).num_vertices);
    }
    shrink(m);
    super::xrs_modload_freeskinfiles(skinfiles);
    super::xrs_modload_sortsurfaces();
    mesh::build_base_poses(m);
    mesh::finish_skeletal(m, areaweighting)
}

/// the sizes of the meshes, and all memory of the model
unsafe fn allocate(m: *mut model_s, file: File, meshes: Records) -> Option<()> {
    let s = &raw mut (*m).surfmesh;
    let (mut vertices, mut triangles) = (0i32, 0i32);
    for r in meshes.iter() {
        // the arrays are inside the file, before memory is allocated for them
        file.records(r.be(44), r.be(32), 8)?;
        file.records(r.be(48), r.be(36), 12)?;
        vertices = vertices.checked_add(r.be(32))?;
        triangles = triangles.checked_add(r.be(36))?;
    }
    super::count_surfaces(m)?;
    (*s).num_vertices = vertices;
    (*s).num_triangles = triangles;
    (*s).num_blends = 0;
    let (bones, surfaces) = ((*m).num_bones, (*m).num_surfaces);
    let poses = product((*m).num_poses, bones)?;
    let mut data = Pieces(super::alloc(skeletal_size(surfaces, triangles, vertices, poses, bones)?));
    take_skeletal(m, &mut data, poses);
    (*m).data_surfaces = super::alloc_type(surfaces)?;
    (*m).data_textures = super::alloc_type((*m).num_textures)?;
    (*m).skinscenes = super::alloc_type((*m).numskins)?;
    (*m).data_bones = super::alloc_type(bones)?;
    (*m).animscenes = super::alloc_type((*m).numframes)?;
    (*s).data_blendweights = super::alloc_type(vertices)?;
    Some(())
}

/// the size of the block that `take_skeletal` divides (DPM, ZYM and PSK have the same)
pub fn skeletal_size(surfaces: i32, triangles: i32, vertices: i32, poses: i32, bones: i32) -> Option<usize> {
    let shorts = if vertices <= 65536 { triangles } else { 0 };
    total(&[(surfaces, 4), (triangles, 12), (shorts, 6), (vertices, 56 + 2 + 8), (poses, 14), (bones, 48)])
}

/// Divides the block for vertices, triangles and poses, in descending order of alignment.
///
/// # Safety
/// `m` has all its counts, `data` is a block of `skeletal_size`
pub unsafe fn take_skeletal(m: *mut model_s, data: &mut Pieces, poses: i32) {
    let s = &raw mut (*m).surfmesh;
    let (vertices, triangles) = ((*s).num_vertices, (*s).num_triangles);
    (*s).data_vertex3f = data.take(vertices * 3);
    (*s).data_svector3f = data.take(vertices * 3);
    (*s).data_tvector3f = data.take(vertices * 3);
    (*s).data_normal3f = data.take(vertices * 3);
    (*s).data_texcoordtexture2f = data.take(vertices * 2);
    (*m).data_baseboneposeinverse = data.take((*m).num_bones * 12);
    (*m).modelsurfaces_sorted = data.take((*m).num_surfaces);
    (*s).data_element3i = data.take(triangles * 3);
    (*s).blends = data.take(vertices);
    if vertices <= 65536 {
        (*s).data_element3s = data.take(triangles * 3);
    }
    (*m).data_poses7s = data.take(poses * 7);
    (*s).data_skeletalindex4ub = data.take(vertices * 4);
    (*s).data_skeletalweight4ub = data.take(vertices * 4);
}

/// scenes, poses and all meshes
unsafe fn load_geometry(m: *mut model_s, file: File, meshes: Records, frames: Records) -> Option<()> {
    let mut poses = Vec::with_capacity(frames.iter().len());
    for (i, r) in frames.iter().enumerate() {
        let scene = (*m).animscenes.add(i);
        core::ptr::copy_nonoverlapping(r.ptr(0), &raw mut (*scene).name as *mut c_char, 32);
        super::single_scene(scene, i as i32);
        poses.push(file.records(r.be(64), (*m).num_bones, 48)?);
    }
    let base = mesh::load_matrix_poses(m, |frame, bone| poses[frame].at(bone).be_floats(0));
    // the bones' matrices in frame 0, to reconstruct the base mesh from the weighted vertices of the file
    let base = mesh::concat_bones(m, base);

    let mut blends = Blends::begin(m);
    let loaded = load_meshes(m, file, meshes, &base, &mut blends);
    blends.end();
    loaded
}

unsafe fn load_meshes(m: *mut model_s, file: File, meshes: Records, base: &[M34], blends: &mut Blends) -> Option<()> {
    let (mut firstvertex, mut firsttriangle) = (0, 0);
    for (i, r) in meshes.iter().enumerate() {
        let (vertices, triangles) = (r.be(32), r.be(36));
        super::has_vertices(m, firstvertex, vertices, triangles)?;
        *(*m).modelsurfaces_sorted.add(i) = i as c_int;
        let surface = (*m).data_surfaces.add(i);
        (*surface).texture = (*m).data_textures.add(i);
        (*surface).num_firsttriangle = firsttriangle;
        (*surface).num_triangles = triangles;
        (*surface).num_firstvertex = firstvertex;
        (*surface).num_vertices = vertices;
        load_elements(m, file.records(r.be(48), triangles, 12)?, firsttriangle as usize, firstvertex);
        let texcoords = slice_mut((*m).surfmesh.data_texcoordtexture2f.wrapping_add(firstvertex as usize * 2), vertices * 2);
        for (o, w) in texcoords.iter_mut().zip(file.records(r.be(44), vertices, 8)?.words()) {
            *o = f32::from_be_bytes(w);
        }
        load_vertices(m, file, r.be(40), base, blends, firstvertex as usize..(firstvertex + vertices) as usize)?;
        firstvertex += vertices;
        firsttriangle += triangles;
    }
    Some(())
}

/// the triangles, turned round: Quake's are clockwise, those of the file counterclockwise
unsafe fn load_elements(m: *mut model_s, elements: Records, first: usize, firstvertex: i32) {
    let s = &raw const (*m).surfmesh;
    for (j, r) in elements.iter().enumerate() {
        let e = [r.be(8), r.be(4), r.be(0)].map(|e| firstvertex.wrapping_add(e));
        *((*s).data_element3i as *mut [i32; 3]).add(first + j) = e;
        if !(*s).data_element3s.is_null() {
            *((*s).data_element3s as *mut [u16; 3]).add(first + j) = e.map(|e| e as u16);
        }
    }
}

/// Vertices of one mesh, each with any number of weights: a position and normal relative to the bone, already
/// multiplied by the influence.
unsafe fn load_vertices(m: *mut model_s, file: File, offset: i32, base: &[M34], blends: &mut Blends, range: core::ops::Range<usize>) -> Option<()> {
    let s = &raw const (*m).surfmesh;
    let mut at = usize::try_from(offset).ok()?;
    for i in range {
        let numweights = file.record(at, 4)?.be(0).max(0);
        let records = file.records(at + 4, numweights, 32)?;
        at += 4 + records.bytes().len();
        let mut w = Weights::default();
        let (mut vertex, mut normal) = ([0.0f32; 3], [0.0f32; 3]);
        for (k, r) in records.iter().enumerate() {
            let bone = r.be(28);
            let b = base.get(usize::try_from(bone).ok()?)?;
            let [x, y, z, influence] = r.be_floats(0);
            let v = transform([x, y, z], influence, b);
            let n = r.be_floats::<3>(16);
            for a in 0..3 {
                vertex[a] += v[a];
                normal[a] += n[0] * b[a][0] + n[1] * b[a][1] + n[2] * b[a][2];
            }
            if k == 0 {
                w.influence[0] = influence;
                w.bone[0] = bone;
            } else {
                w.insert(bone, influence);
            }
        }
        *((*s).data_vertex3f as *mut [f32; 3]).add(i) = vertex;
        *((*s).data_normal3f as *mut [f32; 3]).add(i) = normal;
        blends.set_vertex(i, &w);
    }
    Some(())
}

/// Mod_DARKPLACESMODEL_Load up to the collision tree. False if the model stays empty, with a message.
///
/// # Safety
/// as xrs_modload_iqm, and the buffer is writable
#[no_mangle]
pub unsafe extern "C" fn xrs_modload_dpm(m: *mut model_s, buffer: *mut u8, bufferend: *const u8, areaweighting: bool) -> bool {
    let loaded = load(m, buffer, bufferend, areaweighting);
    super::finish(m, loaded)
}
