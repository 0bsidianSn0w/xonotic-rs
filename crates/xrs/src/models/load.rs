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

//! `Mod_LoadModel` and `Mod_UnloadModel`.

use super::env::{same, Env};
use super::surfmesh;
use crate::sys::{model_t, modtype_e, r_meshbuffer_t, surfmesh_t};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;

/// Destroys the buffers of a mesh, except for dynamic ones, which belong to the frame. All vertex arrays are in one
/// buffer.
pub(crate) unsafe fn destroy_buffers(mesh: &mut surfmesh_t, destroy: unsafe extern "C" fn(*mut r_meshbuffer_t)) {
    for buffer in [&mut mesh.data_element3i_indexbuffer, &mut mesh.data_element3s_indexbuffer, &mut mesh.data_vertex3f_vertexbuffer] {
        if !buffer.is_null() && !(**buffer).isdynamic {
            destroy(*buffer);
        }
        *buffer = null_mut();
    }
    mesh.data_svector3f_vertexbuffer = null_mut();
    mesh.data_tvector3f_vertexbuffer = null_mut();
    mesh.data_normal3f_vertexbuffer = null_mut();
    mesh.data_texcoordtexture2f_vertexbuffer = null_mut();
    mesh.data_texcoordlightmap2f_vertexbuffer = null_mut();
    mesh.data_lightmapcolor4f_vertexbuffer = null_mut();
    mesh.data_skeletalindex4ub_vertexbuffer = null_mut();
    mesh.data_skeletalweight4ub_vertexbuffer = null_mut();
}

/// `Mod_UnloadModel`: frees everything, only the name, the parent and whether it is in use stay
pub(super) unsafe fn unload(env: &Env, model: *mut model_t) {
    let model = &mut *model;
    if *env.developer_loading != 0 {
        (env.printf)(c"unloading model %s\n".as_ptr(), model.name.as_ptr());
    }
    if !model.mempool.is_null() {
        destroy_buffers(&mut model.surfmesh, env.destroybuffer);
    }
    // free textures/memory attached to the model
    (env.freetexturepool)(&mut model.texturepool);
    (env.freepool)(&mut model.mempool);
    // clear the struct to make it available
    let (name, parent, used) = (model.name, model.brush.parentmodel, model.used);
    core::ptr::write_bytes(model, 0, 1);
    // only the text, not what was behind it
    for (to, &from) in model.name.iter_mut().zip(name.iter().take_while(|&&c| c != 0)) {
        *to = from;
    }
    model.brush.parentmodel = parent;
    model.used = used;
}

/// `strcasecmp(a, b) == 0`
unsafe fn same_ignoring_case(a: *const c_char, b: *const c_char) -> bool {
    CStr::from_ptr(a).to_bytes().eq_ignore_ascii_case(CStr::from_ptr(b).to_bytes())
}

/// The model "null", which is invisible. No file is needed.
unsafe fn load_null(env: &Env, model: *mut model_t) {
    if (*model).loaded {
        return;
    }
    if !(*model).mempool.is_null() {
        unload(env, model);
    }
    if *env.developer_loading != 0 {
        (env.printf)(c"loading model %s\n".as_ptr(), (*model).name.as_ptr());
    }
    let m = &mut *model;
    m.used = true;
    m.crc = u32::MAX;
    m.normalmins = [0.0; 3];
    m.normalmaxs = [0.0; 3];
    m.yawmins = [0.0; 3];
    m.yawmaxs = [0.0; 3];
    m.rotatedmins = [0.0; 3];
    m.rotatedmaxs = [0.0; 3];
    m.modeldatatypestring = c"null".as_ptr();
    m.type_ = modtype_e::mod_null;
    m.Draw = env.drawnull;
    m.numframes = 2;
    m.numskins = 1;
    // no fatal errors occurred, so this model is ready to use
    m.loaded = true;
}

/// Loads the contents of a file with the first loader that knows it. False if none does.
unsafe fn load_file(env: &Env, model: *mut model_t, data: *mut c_void, size: usize) -> bool {
    let extension = (env.fileextension)((*model).name.as_ptr());
    let mut loader = env.loaders;
    let load = loop {
        let l = &*loader;
        let Some(load) = l.load else { return false };
        // headerless formats can just load based on extension, otherwise match the magic string
        let matches = if l.header.is_null() {
            !l.extension.is_null() && same_ignoring_case(extension, l.extension)
        } else {
            size >= l.headersize && core::slice::from_raw_parts(data as *const u8, l.headersize) == core::slice::from_raw_parts(l.header as *const u8, l.headersize)
        };
        if matches {
            break load;
        }
        loader = loader.add(1);
    };
    load(model, data, data.byte_add(size));
    (env.free)(data);

    surfmesh::find_potential_deforms(&mut *model);

    let mut path = [0 as c_char; 1024];
    let mut size = 0;
    (env.snprintf)(path.as_mut_ptr(), path.len(), c"%s.framegroups".as_ptr(), (*model).name.as_ptr());
    let groups = (env.loadfile)(path.as_ptr(), *env.tempmempool, false, &mut size);
    if !groups.is_null() {
        (env.framegroupify)(model, groups as *const c_char);
        (env.free)(groups as *mut c_void);
    }
    surfmesh::set_draw_sky_and_water(env, &mut *model);
    surfmesh::build_vbos(env);
    true
}

/// `Mod_LoadModel`
pub(super) unsafe fn load(env: &Env, model: *mut model_t, crash: bool, checkdisk: bool) {
    (*model).used = true;
    let name = (*model).name.as_ptr();
    if *name == b'*' as c_char {
        return; // submodel
    }
    if same(name, c"null".as_ptr()) {
        return load_null(env, model);
    }

    let (mut crc, mut data, mut size) = (0, null_mut(), 0);
    // even if the model is loaded it still may need reloading...
    // if it is not loaded or checkdisk is true we need to calculate the crc
    if !(*model).loaded || checkdisk {
        if checkdisk && (*model).loaded {
            (env.dprintf)(c"checking model %s\n".as_ptr(), name);
        }
        data = (env.loadfile)(name, *env.tempmempool, false, &mut size) as *mut c_void;
        if !data.is_null() {
            crc = (env.crc)(data as *const u8, size as usize) as u32;
            // we need to reload the model if the crc does not match
            if (*model).crc != crc {
                (*model).loaded = false;
            }
        }
    }
    // if the model is already loaded and checks passed, just return
    if (*model).loaded {
        if !data.is_null() {
            (env.free)(data);
        }
        return;
    }
    if *env.developer_loading != 0 {
        (env.printf)(c"loading model %s\n".as_ptr(), name);
    }
    (env.pushloading)(name, 1.0);

    // LadyHavoc: unload the existing model in this slot (if there is one)
    if !(*model).mempool.is_null() {
        unload(env, model);
    }

    let m = &mut *model;
    m.used = true;
    m.crc = crc;
    // errors can prevent the corresponding loaded = true
    m.loaded = false;
    // default lightmap scale
    m.lightmapscale = 1.0;
    // default model radius and bounding box (mainly for missing models)
    m.radius = 16.0;
    m.normalmins = [-16.0; 3];
    m.normalmaxs = [16.0; 3];
    m.yawmins = [-16.0; 3];
    m.yawmaxs = [16.0; 3];
    m.rotatedmins = [-16.0; 3];
    m.rotatedmaxs = [16.0; 3];

    if (*env.q3shaders_mem).is_null() {
        // load q3 shaders for the first time, or after a level change
        (env.loadshaders)();
    }
    if !data.is_null() {
        // all models use memory, so allocate a memory pool
        (*model).mempool = (env.allocpool)(name);
        // we need to have a reference to the base model in case we're parsing submodels
        *env.loadmodel = model;
        if !load_file(env, model, data, size as usize) {
            (env.printf)(c"^1Mod_LoadModel: model \"%s\" is of unknown/unsupported type\n".as_ptr(), name);
        }
    } else if crash {
        // LadyHavoc: Sys_Error was *ANNOYING*
        (env.printf)(c"^1Mod_LoadModel: %s not found\n".as_ptr(), name);
    }
    // no fatal errors occurred, so this model is ready to use
    (*model).loaded = true;
    (env.poploading)(false);
}

/// `Mod_LoadModel`
/// # Safety
/// `env` as the engine sets it up, a model of its cache.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_load(env: *const Env, model: *mut model_t, crash: bool, checkdisk: bool) {
    load(&*env, model, crash, checkdisk);
}

/// `Mod_UnloadModel`
/// # Safety
/// `env` as the engine sets it up, a model of the cache or a mesh.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_unload(env: *const Env, model: *mut model_t) {
    unload(&*env, model);
}

