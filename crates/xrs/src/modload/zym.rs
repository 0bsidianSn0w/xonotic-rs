// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c and engine/model_zymotic.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Zymotic models (ZYM): Mod_ZYMOTICMODEL_Load. Everything is big endian.

use super::dpm::{skeletal_size, take_skeletal};
use super::file::{swap_header, File, Record, Records};
use super::mesh::{self, transform};
use super::{name, product, total, Loaded, Pieces};
use crate::sys::{aliasbone_s, animscene_s, model_s, modtype_t, synctype_t};
use core::ffi::{c_char, c_int, c_void};
use core::mem::size_of;

/// zymtype1header_t
const HEADER: usize = 140;

// start fields of the lumps in the header, each followed by the length
const SCENES: usize = 68;
const POSES: usize = 76;
const BONES: usize = 84;
const VERTBONECOUNTS: usize = 92;
const VERTS: usize = 100;
const TEXCOORDS: usize = 108;
const RENDER: usize = 116;
const SHADERS: usize = 124;

unsafe fn load(m: *mut model_s, buffer: *mut u8, bufferend: *const u8, areaweighting: bool) -> Loaded {
    let h = File::new(buffer, bufferend)?.record(0usize, HEADER)?;
    if &h.0[..12] != b"ZYMOTICMODEL" {
        super::xrs_modload_error(c"Mod_ZYMOTICMODEL_Load: %s is not a zymotic model".as_ptr(), name(m));
    }
    if h.be(12) != 1 {
        super::xrs_modload_error(c"Mod_ZYMOTICMODEL_Load: only type 1 (skeletal pose) models are currently supported (name = %s)".as_ptr(), name(m));
    }
    (*m).modeldatatypestring = c"ZYM".as_ptr();
    (*m).type_ = modtype_t::mod_alias;
    (*m).synctype = synctype_t::ST_RAND;

    swap_header(buffer, 12..HEADER);
    let file = File::new(buffer, bufferend)?;
    let h = file.record(0usize, HEADER)?;
    let (numverts, numtris, numshaders, numbones, numscenes) = (h.ne(48), h.ne(52), h.ne(56), h.ne(60), h.ne(64));
    if numtris < 1 || numverts < 3 || numshaders < 1 {
        super::xrs_modload_printf(c"%s has no geometry\n".as_ptr(), name(m));
        return Some(false);
    }
    if numscenes < 1 || h.ne(POSES + 4) < 48 {
        super::xrs_modload_printf(c"%s has no animations\n".as_ptr(), name(m));
        return Some(false);
    }
    super::xrs_modload_setfunctions(super::ANIMATE_SKELETAL);
    (*m).numframes = numscenes;
    (*m).num_surfaces = numshaders;
    let skinfiles = super::load_skinfiles(m);
    (*m).skinscenes = super::alloc(total(&[((*m).numskins, size_of::<animscene_s>())])?) as *mut animscene_s;
    super::skin_scenes(m);
    // (the C also takes the bounding box of the header, but replaces it at the end)

    // the C divides by a zero here
    if numbones < 1 {
        return None;
    }
    let numposes = h.ne(POSES + 4) / numbones / 48;
    load_scenes(m, file.records(h.ne(SCENES), numscenes, 76)?, numposes)?;
    load_bones(m, file.records(h.ne(BONES), numbones, 40)?)?;
    for (i, w) in file.records(h.ne(VERTBONECOUNTS), numverts, 4)?.words().enumerate() {
        if i32::from_be_bytes(w) != 1 {
            super::xrs_modload_error(c"%s bonecount[%i] != 1 (vertex weight support is impossible in this format)".as_ptr(), name(m), i as i32);
        }
    }

    (*m).num_poses = numposes;
    super::count_surfaces(m)?;
    let s = &raw mut (*m).surfmesh;
    (*s).num_vertices = numverts;
    (*s).num_triangles = numtris;
    (*s).num_blends = 0;
    (*s).data_blendweights = core::ptr::null_mut();
    // the C allocates an (unused) buffer of this length
    if h.ne(VERTS + 4) < 0 {
        return None;
    }
    let render = render_list(m, file, h, numshaders, numtris)?;
    let poses = product(numposes, numbones)?;
    let pose_records = file.records(h.ne(POSES), poses, 48)?;
    let mut data = Pieces(super::alloc(skeletal_size(numshaders, numtris, numverts, poses, numbones)?));
    take_skeletal(m, &mut data, poses);
    (*m).data_surfaces = super::alloc_type(numshaders)?;
    (*m).data_textures = super::alloc_type((*m).num_textures)?;

    load_vertices(m, pose_records, file.records(h.ne(VERTS), numverts, 16)?)?;
    let texcoords = (*s).data_texcoordtexture2f as *mut [f32; 2];
    for (i, r) in file.records(h.ne(TEXCOORDS), numverts, 8)?.iter().enumerate() {
        let [x, y] = r.be_floats(0);
        // T is the other way up in OpenGL
        *texcoords.add(i) = [x, 1.0 - y];
    }
    load_surfaces(m, file, h, render, skinfiles)?;
    super::xrs_modload_freeskinfiles(skinfiles);
    super::xrs_modload_sortsurfaces();

    mesh::copy_elements(m);
    super::xrs_modload_validateelements((*s).data_element3i, (*s).data_element3s, numtris, 0, numverts);
    mesh::build_base_poses(m);
    mesh::build_normals(m, areaweighting);
    mesh::finish_skeletal(m, areaweighting)
}

unsafe fn load_scenes(m: *mut model_s, scenes: Records, numposes: i32) -> Option<()> {
    let count = scenes.iter().len() as i32;
    (*m).animscenes = super::alloc(total(&[(count, size_of::<animscene_s>())])?) as *mut animscene_s;
    for (i, r) in scenes.iter().enumerate() {
        let scene = (*m).animscenes.add(i);
        core::ptr::copy_nonoverlapping(r.ptr(0), &raw mut (*scene).name as *mut c_char, 32);
        let (first, count, [framerate]) = (r.be(68), r.be(72), r.be_floats(60));
        (*scene).firstframe = first;
        (*scene).framecount = count;
        (*scene).framerate = framerate;
        (*scene).loop_ = (r.be(64) & 1 == 0) as c_int;
        if first as u32 >= numposes as u32 {
            super::xrs_modload_error(c"%s scene->firstframe (%i) >= numposes (%i)".as_ptr(), name(m), first, numposes);
        }
        if (first as u32).wrapping_add(count as u32) > numposes as u32 {
            super::xrs_modload_error(c"%s scene->firstframe (%i) + framecount (%i) >= numposes (%i)".as_ptr(), name(m), first, count, numposes);
        }
        if framerate < 0.0 {
            super::xrs_modload_error(c"%s scene->framerate (%f) < 0".as_ptr(), name(m), framerate as f64);
        }
    }
    Some(())
}

unsafe fn load_bones(m: *mut model_s, bones: Records) -> Option<()> {
    (*m).num_bones = bones.iter().len() as i32;
    (*m).data_bones = super::alloc(total(&[((*m).num_bones, size_of::<aliasbone_s>())])?) as *mut aliasbone_s;
    for (i, r) in bones.iter().enumerate() {
        let bone = (*m).data_bones.add(i);
        core::ptr::copy_nonoverlapping(r.ptr(0), &raw mut (*bone).name as *mut c_char, 32);
        (*bone).flags = r.be(32);
        (*bone).parent = r.be(36);
        if (*bone).parent >= i as i32 {
            super::xrs_modload_error(c"%s bone[%i].parent >= %i".as_ptr(), name(m), i as i32, i as i32);
        }
    }
    Some(())
}

/// The triangles of all surfaces, each run after its length. Checked before memory is allocated for them.
unsafe fn render_list<'a>(m: *mut model_s, file: File<'a>, h: Record, numshaders: i32, numtris: i32) -> Option<Records<'a>> {
    let length = h.ne(RENDER + 4);
    let count = numshaders as i64 * 4 + numtris as i64 * 12;
    if length as i64 != count {
        super::xrs_modload_error(c"%s renderlist is wrong size (%i bytes, should be %i bytes)".as_ptr(), name(m), length, count as i32);
    }
    file.records(h.ne(RENDER), length / 4, 4)
}

/// Poses, and the vertices in the base pose. Each vertex hangs on one bone, relative to it.
unsafe fn load_vertices(m: *mut model_s, poses: Records, vertices: Records) -> Option<()> {
    let s = &raw const (*m).surfmesh;
    let num_bones = (*m).num_bones as usize;
    let base = mesh::load_matrix_poses(m, |frame, bone| poses.at(frame * num_bones + bone).be_floats(0));
    let base = mesh::concat_bones(m, base);
    for (i, r) in vertices.iter().enumerate() {
        let bone = r.be(0);
        let b = base.get(usize::try_from(bone).ok()?)?;
        *((*s).data_vertex3f as *mut [f32; 3]).add(i) = transform(r.be_floats(4), 1.0, b);
        *(*s).blends.add(i) = bone as u16;
        *((*s).data_skeletalindex4ub as *mut [u8; 4]).add(i) = [bone as u8, 0, 0, 0];
        *((*s).data_skeletalweight4ub as *mut [u8; 4]).add(i) = [255, 0, 0, 0];
    }
    Some(())
}

unsafe fn load_surfaces(m: *mut model_s, file: File, h: Record, render: Records, skinfiles: *mut c_void) -> Option<()> {
    let s = &raw const (*m).surfmesh;
    let corrupt = c"%s corrupt renderlist (wrong size)";
    let numverts = (*s).num_vertices;
    let end = render.bytes().len() / 4;
    let (mut at, mut firsttriangle) = (0usize, 0i32);
    for i in 0..(*m).num_surfaces {
        if at >= end {
            super::xrs_modload_error(corrupt.as_ptr(), name(m));
        }
        let count = render.at(at).be(0);
        at += 1;
        // the last run ends with the list
        let stop = at as i64 + count as i64 * 3;
        if count < 0 || stop > end as i64 || (i == (*m).num_surfaces - 1 && stop != end as i64) {
            super::xrs_modload_error(corrupt.as_ptr(), name(m));
        }
        *(*m).modelsurfaces_sorted.add(i as usize) = i;
        let texture = (*m).data_textures.add(i as usize);
        let surface = (*m).data_surfaces.add(i as usize);
        (*surface).texture = texture;
        (*surface).num_firsttriangle = firsttriangle;
        (*surface).num_triangles = count;

        // turned round, and the range of vertices they use
        let out = super::slice_mut(((*s).data_element3i as *mut [i32; 3]).add(firsttriangle as usize), count);
        let (mut first, mut last) = (numverts, 0);
        for (j, o) in out.iter_mut().enumerate() {
            let r = |k: usize| render.at(at + j * 3 + k).be(0);
            *o = [r(2), r(1), r(0)];
            for &e in o.iter() {
                if e as u32 >= numverts as u32 {
                    super::xrs_modload_error(c"%s corrupt renderlist (out of bounds index)".as_ptr(), name(m));
                }
                first = first.min(e);
                last = last.max(e);
            }
        }
        at = stop as usize;
        firsttriangle += count;
        (*surface).num_firstvertex = first;
        (*surface).num_vertices = last + 1 - first;

        // zym models have no named sections: the shader's name is the section's name
        let shader = file.text(h.ne(SHADERS) as i64 + i as i64 * 32)?;
        super::xrs_modload_buildskins(texture, skinfiles, shader, shader);
    }
    Some(())
}

/// Mod_ZYMOTICMODEL_Load up to the collision tree. False if the model stays empty, with a message.
///
/// # Safety
/// as xrs_modload_iqm, and the buffer is writable
#[no_mangle]
pub unsafe extern "C" fn xrs_modload_zym(m: *mut model_s, buffer: *mut u8, bufferend: *const u8, areaweighting: bool) -> bool {
    let loaded = load(m, buffer, bufferend, areaweighting);
    super::finish(m, loaded)
}
