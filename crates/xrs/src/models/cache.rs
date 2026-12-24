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

//! The models by name. They stay in memory from one map to the next if both use them.

use super::env::{copy_name, same, Env, DEDICATED, MAX_QPATH};
use super::load::{load, unload};
use crate::sys::{memexpandablearray_t, model_t, texture_t};
use crate::v4::prefetch;
use core::ffi::{c_char, c_int};
use core::ptr::null_mut;

/// The array of all models. A model is larger than 3 KB, so a loop over them asks for the next one early.
#[derive(Clone, Copy)]
pub(super) struct Models(*mut memexpandablearray_t);

impl Models {
    pub fn new(env: &Env) -> Models {
        Models(env.models)
    }
    /// one more than the last index in use (`Mem_ExpandableArray_IndexRange`)
    pub unsafe fn range(self) -> usize {
        let l = &*self.0;
        let per = l.numrecordsperarray;
        for i in (0..l.numarrays).rev() {
            let flags = (*l.arrays.add(i)).allocflags;
            if let Some(j) = (0..per).rev().find(|&j| *flags.add(j) != 0) {
                return i * per + j + 1;
            }
        }
        0
    }
    /// The model at an index, null if it isn't in use. The array may grow or move while a loop runs, the models don't.
    #[inline(always)]
    pub unsafe fn at(self, index: usize) -> *mut model_t {
        let l = &*self.0;
        let (i, j) = (index / l.numrecordsperarray, index % l.numrecordsperarray);
        if i >= l.numarrays {
            return null_mut();
        }
        let array = &*l.arrays.add(i);
        if j + 1 < l.numrecordsperarray {
            prefetch(array.data.add((j + 1) * l.recordsize));
        }
        if *array.allocflags.add(j) == 0 {
            return null_mut();
        }
        array.data.add(j * l.recordsize) as *mut model_t
    }
}

/// `Mod_FindName`: the model of that name, a new one if there is none yet
unsafe fn find(env: &Env, name: *const c_char, parentname: *const c_char) -> *mut model_t {
    if *name == 0 {
        (env.error)(c"Mod_ForName: empty name".as_ptr());
        return null_mut();
    }
    let parentname = if parentname.is_null() { c"".as_ptr() } else { parentname };
    let models = Models::new(env);
    // search the currently loaded models
    for i in 0..models.range() {
        let model = models.at(i);
        if model.is_null() || !same((*model).name.as_ptr(), name) {
            continue;
        }
        let parent = (*model).brush.parentmodel;
        if if parent.is_null() { *parentname == 0 } else { *parentname != 0 && same((*parent).name.as_ptr(), parentname) } {
            (*model).used = true;
            return model;
        }
    }
    // no match found, create a new one
    let model = (env.allocrecord)(env.models) as *mut model_t;
    copy_name(env, c"Mod_FindName", (*model).name.as_mut_ptr(), name, MAX_QPATH);
    (*model).brush.parentmodel = if *parentname != 0 { find(env, parentname, core::ptr::null()) } else { null_mut() };
    (*model).loaded = false;
    (*model).used = true;
    model
}

/// `Mod_FindName`
/// # Safety
/// `env` as the engine sets it up, C strings; `parentname` may be null.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_find(env: *const Env, name: *const c_char, parentname: *const c_char) -> *mut model_t {
    find(&*env, name, parentname)
}

/// `Mod_ClearUsed`
/// # Safety
/// `env` as the engine sets it up.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_clearused(env: *const Env) {
    let models = Models::new(&*env);
    for i in 0..models.range() {
        let model = models.at(i);
        if !model.is_null() && (*model).name[0] != 0 {
            (*model).used = false;
        }
    }
}

/// `Mod_PurgeUnused`
/// # Safety
/// `env` as the engine sets it up.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_purgeunused(env: *const Env) {
    let env = &*env;
    let models = Models::new(env);
    for i in 0..models.range() {
        let model = models.at(i);
        if !model.is_null() && (*model).name[0] != 0 && !(*model).used {
            unload(env, model);
            (env.freerecord)(env.models, model as *mut _);
        }
    }
}

/// Loads all models again that are in use (`mod_start`), with `checkdisk` only those whose file has changed
/// (`Mod_Reload`).
///
/// # Safety
/// `env` as the engine sets it up, a C string.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_reload(env: *const Env, message: *const c_char, checkdisk: bool) {
    let env = &*env;
    let models = Models::new(env);
    // submodels come with their map
    let wanted = |i: usize| {
        let model = models.at(i);
        (!model.is_null() && (*model).name[0] != 0 && (*model).name[0] != b'*' as c_char && (*model).used).then_some(model)
    };
    // only those that are there now
    let range = models.range();
    (env.pushloading)(message, 1.0);
    let count = (0..range).filter(|&i| wanted(i).is_some()).count();
    for i in 0..range {
        if let Some(model) = wanted(i) {
            (env.pushloading)((*model).name.as_ptr(), (1.0 / count as f64) as f32);
            load(env, model, true, checkdisk);
            (env.poploading)(false);
        }
    }
    (env.poploading)(false);
}

/// `mod_shutdown`: unloads all models
/// # Safety
/// `env` as the engine sets it up.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_unloadall(env: *const Env) {
    let env = &*env;
    let models = Models::new(env);
    for i in 0..models.range() {
        let model = models.at(i);
        if !model.is_null() && ((*model).loaded || !(*model).mempool.is_null()) {
            unload(env, model);
        }
    }
}

unsafe fn mark_textures(env: &Env, textures: *const texture_t, count: c_int) {
    if textures.is_null() {
        return;
    }
    for i in 0..count.max(0) as usize {
        // materialshaderpass and backgroundshaderpass point to shaderpasses[] and so do the pre/post shader ranges, so
        // this catches all of them...
        for pass in (*textures.add(i)).shaderpasses {
            if let Some(pass) = pass.as_ref() {
                for &frame in pass.skinframes.iter().take(pass.numframes.max(0) as usize) {
                    (env.skinframe_markused)(frame);
                }
            }
        }
    }
}

/// `mod_newmap`: keeps the textures of loaded models and takes the stains off the maps
/// # Safety
/// `env` as the engine sets it up.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_newmap(env: *const Env) {
    let env = &*env;
    let models = Models::new(env);
    let range = models.range();
    let loaded = || {
        (0..range).filter_map(move |i| {
            let model = models.at(i);
            (!model.is_null() && !(*model).mempool.is_null()).then_some(model)
        })
    };
    for model in loaded() {
        mark_textures(env, (*model).data_textures, (*model).num_textures);
        for sky in [(*model).brush.solidskyskinframe, (*model).brush.alphaskyskinframe] {
            if !sky.is_null() {
                (env.skinframe_markused)(sky);
            }
        }
    }
    if *env.stainmaps_clearonload == 0 {
        return;
    }
    for model in loaded() {
        let model = &*model;
        if model.data_surfaces.is_null() {
            continue;
        }
        for i in 0..model.num_surfaces.max(0) as usize {
            let info = (*model.data_surfaces.add(i)).lightmapinfo;
            if info.is_null() || (*info).stainsamples.is_null() {
                continue;
            }
            let size = ((*info).extents[0] >> 4).wrapping_add(1).wrapping_mul(((*info).extents[1] >> 4).wrapping_add(1)).wrapping_mul(3);
            core::ptr::write_bytes((*info).stainsamples, 255, size.max(0) as usize);
            *model.brushq1.lightmapupdateflags.add(i) = 1;
        }
    }
}

/// `Mod_Print_f`: the modellist command
/// # Safety
/// `env` as the engine sets it up.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_print(env: *const Env) {
    let env = &*env;
    let models = Models::new(env);
    (env.print)(c"Loaded models:\n".as_ptr());
    for i in 0..models.range() {
        let model = models.at(i);
        if model.is_null() || (*model).name[0] == 0 || (*model).name[0] == b'*' as c_char {
            continue;
        }
        let kilobytes = (*model).mempool.as_ref().map_or(0, |pool| ((pool.totalsize + 1023) / 1024) as c_int);
        let submodels = (*model).brush.numsubmodels;
        if submodels != 0 {
            (env.printf)(c"%4iK %s (%i submodels)\n".as_ptr(), kilobytes, (*model).name.as_ptr(), submodels);
        } else {
            (env.printf)(c"%4iK %s\n".as_ptr(), kilobytes, (*model).name.as_ptr());
        }
    }
}

/// a dedicated server has nothing to draw
pub(super) unsafe fn dedicated(env: &Env) -> bool {
    *env.clientstate == DEDICATED
}
