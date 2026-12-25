// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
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

//! Skin files, and the skins of Quake 2 models.

use super::env::{Env, SkinFile, MAX_QPATH, SUPERCONTENTS_SOLID};
use crate::material::env::material as mf;
use crate::modload::file::File;
use crate::models::env::same;
use crate::sys::{animscene_t, model_t, texture_t};
use core::ffi::{c_char, c_int};

/// MD2_SKINNAME
const SKINNAME: usize = 64;

/// loads the shader or image `name`, whose extension doesn't matter
unsafe fn load(env: &Env, m: &model_t, skin: *mut texture_t, name: *const c_char, fromskinfile: bool) {
    let mut stripped = [0 as c_char; MAX_QPATH];
    (env.stripextension)(name, stripped.as_mut_ptr(), stripped.len());
    if fromskinfile && *env.developer_extra != 0 {
        (env.dprintf)(c"--> got %s from skin file\n".as_ptr(), stripped.as_ptr());
    }
    (env.loadtexture)(m.mempool, m.name.as_ptr(), skin, stripped.as_ptr(), true, true, env.skinflags(), mf::WALL);
}

/// `Mod_BuildAliasSkinsFromSkinFiles`: the textures of one mesh in all skins
unsafe fn build_skins(env: &Env, m: &model_t, mut skin: *mut texture_t, mut file: *const SkinFile, meshname: *const c_char, shadername: *const c_char) {
    let verbose = *env.developer_extra != 0;
    if verbose {
        (env.dprintf)(c"Looking up texture for %s (default: %s)\n".as_ptr(), meshname, shadername);
    }
    if file.is_null() {
        if verbose {
            (env.dprintf)(c"--> using default\n".as_ptr());
        }
        return load(env, m, skin, shadername, false);
    }
    while !file.is_null() {
        core::ptr::write_bytes(skin, 0, 1);
        let mut item = (*file).items;
        while !item.is_null() && !same((*item).name.as_ptr(), meshname) {
            item = (*item).next;
        }
        if !item.is_null() {
            load(env, m, skin, (*item).replacement.as_ptr(), true);
        } else {
            // don't render unmentioned meshes
            (env.loadmaterial)(m.mempool, skin, meshname, SUPERCONTENTS_SOLID, mf::WALL, (env.loadmissing)());
            if verbose {
                (env.dprintf)(c"--> skipping\n".as_ptr());
            }
            (*skin).currentmaterialflags = mf::NOSHADOW | mf::NODRAW;
            (*skin).basematerialflags = mf::NOSHADOW | mf::NODRAW;
        }
        file = (*file).next;
        // the textures are arranged as [numskins][numsurfaces]
        skin = skin.wrapping_offset(m.num_surfaces as isize);
    }
}

/// `Mod_BuildAliasSkinsFromSkinFiles`
///
/// # Safety
/// `env` as the engine sets it up, a model with textures for all skin files, C strings.
#[no_mangle]
pub unsafe extern "C" fn xrs_skins_build(env: *const Env, model: *const model_t, skin: *mut texture_t, file: *const SkinFile, meshname: *const c_char, shadername: *const c_char) {
    build_skins(&*env, &*model, skin, file, meshname, shadername);
}

/// textures for `skins` skins
pub(super) unsafe fn alloc_textures(env: &Env, m: &mut model_t, skins: c_int) {
    m.num_textures = m.num_surfaces * skins;
    m.num_texturesperskin = m.num_surfaces;
    m.data_textures = env.array(m, m.num_textures.max(0) as usize);
}

/// a scene of one image for each skin, without a name
pub(super) unsafe fn single_scenes(m: &mut model_t) {
    for i in 0..m.numskins {
        let scene = &mut *m.skinscenes.offset(i as isize);
        scene.firstframe = i;
        scene.framecount = 1;
        scene.loop_ = 1;
        scene.framerate = 10.0;
    }
}

/// The skins of a model with one mesh from its skin files, if it has any
pub(super) unsafe fn from_skin_files(env: &Env, model: *mut model_t) -> bool {
    // this sets the number of skins
    let files = (env.loadskinfiles)();
    if files.is_null() {
        return false;
    }
    let m = &mut *model;
    alloc_textures(env, m, m.numskins);
    build_skins(env, m, m.data_textures, files, c"default".as_ptr(), c"".as_ptr());
    (env.freeskinfiles)(files);
    true
}

/// The skins of a Quake 2 model, `offset` is where their names are in the file. False if the file is broken.
///
/// # Safety
/// `env` as the engine sets it up, the model that is being loaded with its header read, the whole file and a 0 byte
/// after it.
#[no_mangle]
pub unsafe extern "C" fn xrs_skins_md2(env: *const Env, model: *mut model_t, buffer: *const u8, bufferend: *const u8, offset: c_int) -> bool {
    let env = &*env;
    if !from_skin_files(env, model) {
        let m = &mut *model;
        if m.numskins != 0 {
            // skins found (most likely not a player model)
            let Some(names) = File::new(buffer, bufferend).and_then(|f| f.records(offset, m.numskins, SKINNAME)) else { return false };
            alloc_textures(env, m, m.numskins);
            for (i, name) in names.iter().enumerate() {
                let skin = m.data_textures.add(i * m.num_surfaces as usize);
                (env.loadtexture)(m.mempool, m.name.as_ptr(), skin, name.ptr(0), true, true, env.skinflags(), mf::WALL);
            }
        } else {
            // no skins (most likely a player model)
            m.numskins = 1;
            alloc_textures(env, m, 1);
            (env.loadmaterial)(m.mempool, m.data_textures, m.name.as_ptr(), SUPERCONTENTS_SOLID, mf::WALL, (env.loadmissing)());
        }
    }
    let m = &mut *model;
    m.skinscenes = env.array::<animscene_t>(m, m.numskins.max(0) as usize);
    single_scenes(m);
    true
}
