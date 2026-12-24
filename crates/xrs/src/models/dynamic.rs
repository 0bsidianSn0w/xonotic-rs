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

//! `Mod_Mesh_*`: models without a file whose surfaces are added while drawing, for the user interface and the
//! polygons of the game. [`crate::meshbuild`] adds their vertices and triangles.

use super::env::{same, Env};
use crate::material::env::{gl, material as mf};
use crate::rmain::env::Global;
use crate::sys::{model_t, msurface_t, texture_t};
use core::ffi::{c_char, c_int, c_void};
use core::mem::size_of;

/// materials that need a render of the scene from another place
const WATER: c_int = mf::WATERSHADER | mf::REFRACTION | mf::REFLECTION | mf::CAMERA;

/// DRAWFLAG_*
mod drawflag {
    use core::ffi::c_int;
    pub const ADDITIVE: c_int = 1;
    pub const MODULATE: c_int = 2;
    pub const MODULATE2X: c_int = 3;
    pub const SCREEN: c_int = 4;
    pub const MASK: c_int = 0xff;
}

/// Where a texture was found last, by a hash of its name and flags. Only a hint for all models together: each use
/// compares name and flags, and there are no two textures in a model for which both are the same.
static HINTS: Global<[u16; 1024]> = Global::new([0; 1024]);

/// `Mod_Mesh_Reset`: resets the mesh model to have no geometry to render, ready for a new frame
///
/// # Safety
/// A model made by Mod_Mesh_Create.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_mesh_reset(model: *mut model_t) {
    let m = &mut *model;
    let mesh = &mut m.surfmesh;
    if !mesh.data_vertexhash.is_null() && mesh.num_vertices > 0 {
        // the table only ever grows and this is called several times per frame, so clearing all of it is much slower
        // than clearing the slots in use
        for &slot in core::slice::from_raw_parts(mesh.data_vertexhashslot, mesh.num_vertices as usize) {
            if slot >= 0 {
                *mesh.data_vertexhash.add(slot as usize) = -1;
            }
        }
    }
    m.num_surfaces = 0;
    mesh.num_vertices = 0;
    mesh.num_triangles = 0;
    m.DrawSky = None; // will be set if a texture needs it
    m.DrawAddWaterPlanes = None; // will be set if a texture needs it
}

/// `Mod_Mesh_GetTexture`: the material for a shader or image, made at its first use
///
/// # Safety
/// `env` as the engine sets it up, a model made by Mod_Mesh_Create, a C string.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_mesh_gettexture(env: *const Env, model: *mut model_t, name: *const c_char, drawflags: c_int, texflags: c_int, materialflags: c_int) -> *mut texture_t {
    let m = &mut *model;
    let drawflag = drawflags & drawflag::MASK;
    let wanted = |t: &texture_t| t.mesh_drawflag == drawflag && t.mesh_defaulttexflags == texflags && t.mesh_defaultmaterialflags == materialflags && same(t.name.as_ptr(), name);

    let mut hash = (drawflag ^ texflags.wrapping_mul(31) ^ materialflags.wrapping_mul(127)) as u32;
    let mut p = name as *const u8;
    while *p != 0 {
        hash = (hash.rotate_left(5) ^ *p as u32).wrapping_mul(0x9e37_79b9);
        p = p.add(1);
    }
    let hint = (HINTS.get() as *mut u16).add((hash >> 22) as usize);
    let count = m.num_textures.max(0) as usize;
    if (*hint as usize) < count {
        let texture = m.data_textures.add(*hint as usize);
        if wanted(&*texture) {
            return texture;
        }
    }
    for i in 0..count {
        let texture = m.data_textures.add(i);
        if wanted(&*texture) {
            *hint = i.min(u16::MAX as usize) as u16;
            return texture;
        }
    }
    add_texture(&*env, m, name, drawflag, texflags, materialflags)
}

#[cold]
unsafe fn add_texture(env: &Env, m: &mut model_t, name: *const c_char, drawflag: c_int, texflags: c_int, materialflags: c_int) -> *mut texture_t {
    if m.max_textures <= m.num_textures {
        let old = m.data_textures as usize;
        m.max_textures = (m.max_textures * 2).max(1024);
        m.data_textures = (env.realloc)(m.mempool, m.data_textures as *mut c_void, m.max_textures as usize * size_of::<texture_t>()) as *mut texture_t;
        // update the pointers
        for i in 0..m.num_surfaces.max(0) as usize {
            let texture = &mut (*m.data_surfaces.add(i)).texture;
            *texture = m.data_textures.wrapping_byte_add((*texture as usize).wrapping_sub(old));
        }
    }
    let texture = m.data_textures.add(m.num_textures as usize);
    m.num_textures += 1;
    (env.loadtexture)(m.mempool, m.name.as_ptr(), texture, name, true, true, texflags, materialflags);
    let t = &mut *texture;
    t.mesh_drawflag = drawflag;
    t.mesh_defaulttexflags = texflags;
    t.mesh_defaultmaterialflags = materialflags;
    let blend = match drawflag {
        drawflag::ADDITIVE => {
            t.basematerialflags |= mf::ADD | mf::BLENDED;
            t.currentmaterialflags = t.basematerialflags;
            return texture;
        }
        drawflag::MODULATE => [gl::DST_COLOR, gl::ZERO],
        drawflag::MODULATE2X => [gl::DST_COLOR, gl::SRC_COLOR],
        drawflag::SCREEN => [gl::ONE_MINUS_DST_COLOR, gl::ONE],
        _ => return texture,
    };
    t.basematerialflags |= mf::CUSTOMBLEND | mf::BLENDED;
    t.currentmaterialflags = t.basematerialflags;
    t.customblendfunc = blend;
    texture
}

/// `Mod_Mesh_AddSurface`: a surface for triangles with this texture
///
/// # Safety
/// `env` as the engine sets it up, a model made by Mod_Mesh_Create and one of its textures.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_mesh_addsurface(env: *const Env, model: *mut model_t, texture: *mut texture_t, batchwithprevious: bool) -> *mut msurface_t {
    let m = &mut *model;
    // batch if possible; primarily useful for UI rendering where bounding boxes don't matter
    if batchwithprevious && m.num_surfaces > 0 {
        let last = m.data_surfaces.add(m.num_surfaces as usize - 1);
        if (*last).texture == texture {
            return last;
        }
    }
    let env = &*env;
    if m.max_surfaces == m.num_surfaces {
        m.max_surfaces = 2 * m.num_surfaces.max(64);
        m.data_surfaces = (env.realloc)(m.mempool, m.data_surfaces as *mut c_void, m.max_surfaces as usize * size_of::<msurface_t>()) as *mut msurface_t;
        m.modelsurfaces_sorted = (env.realloc)(m.mempool, m.modelsurfaces_sorted as *mut c_void, m.max_surfaces as usize * 4) as *mut c_int;
    }
    let surface = m.data_surfaces.add(m.num_surfaces as usize);
    m.num_surfaces += 1;
    core::ptr::write_bytes(surface, 0, 1);
    (*surface).texture = texture;
    (*surface).num_firsttriangle = m.surfmesh.num_triangles;
    (*surface).num_firstvertex = m.surfmesh.num_vertices;
    let flags = (*texture).basematerialflags;
    if flags & mf::SKY != 0 {
        m.DrawSky = env.drawsky;
    }
    if flags & WATER != 0 {
        m.DrawAddWaterPlanes = env.drawwater;
    }
    surface
}
