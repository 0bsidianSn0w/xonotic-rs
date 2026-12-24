// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_shared.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Vertex buffers, surface order and what a model needs for drawing.

use super::cache::dedicated;
use super::env::Env;
use crate::material::env::material as mf;
use crate::sys::*;
use core::ffi::{c_int, c_uint, c_void};
use core::mem::size_of;
use core::ptr::null_mut;

/// materials that need a render of the scene from another place
const WATER: c_int = mf::WATERSHADER | mf::REFRACTION | mf::REFLECTION | mf::CAMERA;

/// `Mod_FindPotentialDeforms`: whether some shader needs normals and tangents
pub(super) unsafe fn find_potential_deforms(model: &mut model_t) {
    let (mut normals, mut tangents) = (false, false);
    for i in 0..model.num_textures.max(0) as usize {
        let texture = &*model.data_textures.add(i);
        if let Some(pass) = texture.materialshaderpass.as_ref() {
            normals |= pass.tcgen.tcgen as c_uint == q3tcgen_e::Q3TCGEN_ENVIRONMENT as c_uint;
        }
        for deform in &texture.deforms {
            let deform = deform.deform as c_uint;
            normals |= deform != q3deform_e::Q3DEFORM_NONE as c_uint;
            if deform == q3deform_e::Q3DEFORM_AUTOSPRITE as c_uint {
                tangents = true;
                break;
            }
        }
    }
    model.wantnormals = normals;
    model.wanttangents = tangents;
}

/// `Mod_SetDrawSkyAndWater`
pub(super) unsafe fn set_draw_sky_and_water(env: &Env, model: &mut model_t) {
    let mut flags = 0;
    // neighbouring surfaces mostly have the same texture
    let mut last = null_mut();
    for i in model.submodelsurfaces_start as isize..model.submodelsurfaces_end as isize {
        let texture = (*model.data_surfaces.offset(i)).texture;
        if texture != last && !texture.is_null() {
            flags |= (*texture).basematerialflags;
            last = texture;
        }
    }
    model.DrawSky = if flags & mf::SKY != 0 { env.drawsky } else { None };
    model.DrawAddWaterPlanes = if flags & WATER != 0 { env.drawwater } else { None };
}

/// `Mod_SetDrawSkyAndWater`
/// # Safety
/// `env` as the engine sets it up, a model.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_setdrawskyandwater(env: *const Env, model: *mut model_t) {
    set_draw_sky_and_water(&*env, &mut *model);
}

/// `Mod_BuildVBOs`: puts the mesh of the model that is being loaded into buffers
pub(super) unsafe fn build_vbos(env: &Env) {
    if dedicated(env) {
        return;
    }
    let model = &mut **env.loadmodel;
    let name = model.name.as_ptr();
    let mesh = &mut model.surfmesh;
    if mesh.num_vertices == 0 {
        return;
    }
    let (elements, shorts) = (mesh.data_element3i, mesh.data_element3s);
    if *env.gl_paranoid != 0 && !shorts.is_null() && !elements.is_null() {
        for i in 0..mesh.num_triangles.max(0) as usize * 3 {
            let (short, element) = (*shorts.add(i) as c_int, *elements.add(i));
            if short != element {
                (env.printf)(c"^3Mod_BuildVBOs: element %u is incorrect (%u should be %u)\n".as_ptr(), i as c_uint, short, element);
                *shorts.add(i) = element as u16;
            }
        }
    }

    let triangles = mesh.num_triangles as usize;
    // upload short indices as a buffer
    if !shorts.is_null() && mesh.data_element3s_indexbuffer.is_null() {
        mesh.data_element3s_indexbuffer = (env.createbuffer)(shorts as *const c_void, triangles * 6, name, true, false, false, true);
    }
    // upload int indices as a buffer
    if !elements.is_null() && mesh.data_element3i_indexbuffer.is_null() && shorts.is_null() {
        mesh.data_element3i_indexbuffer = (env.createbuffer)(elements as *const c_void, triangles * 12, name, true, false, false, false);
    }

    // only build a vbo if one has not already been created (this is important for brush models which load specially)
    if !mesh.data_vertex3f_vertexbuffer.is_null() {
        return;
    }
    // we put several vertex data streams in the same buffer: where each one is, its size per vertex, its buffer and
    // the place in there
    let streams: [(*const c_void, usize, *mut *mut r_meshbuffer_t, *mut c_int); 9] = [
        (mesh.data_vertex3f as _, 12, &mut mesh.data_vertex3f_vertexbuffer, &mut mesh.data_vertex3f_bufferoffset),
        (mesh.data_svector3f as _, 12, &mut mesh.data_svector3f_vertexbuffer, &mut mesh.data_svector3f_bufferoffset),
        (mesh.data_tvector3f as _, 12, &mut mesh.data_tvector3f_vertexbuffer, &mut mesh.data_tvector3f_bufferoffset),
        (mesh.data_normal3f as _, 12, &mut mesh.data_normal3f_vertexbuffer, &mut mesh.data_normal3f_bufferoffset),
        (mesh.data_texcoordtexture2f as _, 8, &mut mesh.data_texcoordtexture2f_vertexbuffer, &mut mesh.data_texcoordtexture2f_bufferoffset),
        (mesh.data_texcoordlightmap2f as _, 8, &mut mesh.data_texcoordlightmap2f_vertexbuffer, &mut mesh.data_texcoordlightmap2f_bufferoffset),
        (mesh.data_lightmapcolor4f as _, 16, &mut mesh.data_lightmapcolor4f_vertexbuffer, &mut mesh.data_lightmapcolor4f_bufferoffset),
        (mesh.data_skeletalindex4ub as _, 4, &mut mesh.data_skeletalindex4ub_vertexbuffer, &mut mesh.data_skeletalindex4ub_bufferoffset),
        (mesh.data_skeletalweight4ub as _, 4, &mut mesh.data_skeletalweight4ub_vertexbuffer, &mut mesh.data_skeletalweight4ub_bufferoffset),
    ];
    let vertices = mesh.num_vertices as usize;
    let mut size = 0;
    for &(data, bytes, _, offset) in &streams {
        *offset = size as c_int;
        if !data.is_null() {
            size += vertices * bytes;
        }
    }
    let memory = (env.alloc)(*env.tempmempool, size);
    for &(data, bytes, _, offset) in &streams {
        if !data.is_null() {
            core::ptr::copy_nonoverlapping(data as *const u8, (memory as *mut u8).add(*offset as usize), vertices * bytes);
        }
    }
    let buffer = (env.createbuffer)(memory, size, name, false, false, false, false);
    for (i, &(data, _, out, _)) in streams.iter().enumerate() {
        *out = if data.is_null() && i > 0 { null_mut() } else { buffer };
    }
    (env.free)(memory);
}

/// `Mod_BuildVBOs`
/// # Safety
/// `env` as the engine sets it up, with the model that is being loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_buildvbos(env: *const Env) {
    build_vbos(&*env);
}

/// `Mod_MakeSortedSurfaces_qsortsurface_t`: sorted by effect, texture and lightmap, then by index
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct SortKey {
    effect: usize,
    texture: usize,
    lightmap: usize,
    index: c_int,
}

/// `Mod_MakeSortedSurfaces`: makes an optimal set of texture-sorted batches to draw
///
/// # Safety
/// `env` as the engine sets it up, a model with its submodels.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_sortsurfaces(env: *const Env, model: *mut model_t) {
    let env = &*env;
    if dedicated(env) {
        return;
    }
    let m = &mut *model;
    let pool = (**env.loadmodel).mempool;
    let count = m.num_surfaces.max(0) as usize;
    let memory = (env.alloc)(pool, count * size_of::<SortKey>()) as *mut SortKey;
    if m.modelsurfaces_sorted.is_null() {
        m.modelsurfaces_sorted = (env.alloc)(pool, count * 4) as *mut c_int;
    }
    if count == 0 {
        return (env.free)(memory as *mut c_void);
    }
    for i in 0..count {
        let surface = &*m.data_surfaces.add(i);
        memory.add(i).write(SortKey { effect: surface.effect as usize, texture: surface.texture as usize, lightmap: surface.lightmaptexture as usize, index: i as c_int });
    }
    let keys = core::slice::from_raw_parts_mut(memory, count);
    // the goal is to sort by submodel (can't change which submodel a surface belongs to), and then by effects and
    // textures
    for i in 0..m.brush.numsubmodels.max(0) as usize {
        let submodel = &**m.brush.submodels.add(i);
        if let Some(keys) = keys.get_mut(submodel.submodelsurfaces_start as usize..submodel.submodelsurfaces_end.max(submodel.submodelsurfaces_start) as usize) {
            keys.sort_unstable();
        }
    }
    for (i, key) in keys.iter().enumerate() {
        *m.modelsurfaces_sorted.add(i) = key.index;
    }
    (env.free)(memory as *mut c_void);
}

/// `Mod_SnapVertices`: rounds down to multiples of `snap`
///
/// # Safety
/// `count` floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_snapvertices(count: c_int, vertices: *mut f32, snap: f32) {
    if count <= 0 {
        return;
    }
    let inverse = 1.0 / snap as f64;
    for v in core::slice::from_raw_parts_mut(vertices, count as usize) {
        *v = ((*v as f64 * inverse).floor() * snap as f64) as f32;
    }
}
