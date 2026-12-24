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

//! Materials without a shader file.

use super::env::{copy_name, Env};
use crate::material::env::material as mf;
use crate::sys::*;
use core::ffi::{c_char, c_int, c_void};
use core::ptr::null_mut;

/// `Mod_LoadCustomMaterial`
///
/// # Safety
/// `env` as the engine sets it up, a texture and a C string; `skinframe` may be null.
#[no_mangle]
pub unsafe extern "C" fn xrs_models_loadmaterial(env: *const Env, mempool: *mut mempool_t, texture: *mut texture_t, name: *const c_char, supercontents: c_int, materialflags: c_int, skinframe: *mut skinframe_s) {
    let env = &*env;
    let t = &mut *texture;
    if materialflags & (mf::WALL | mf::SKY) == 0 {
        (env.dprintf)(c"^1Custom texture ^3\"%s\" does not have MATERIALFLAG_WALL set\n".as_ptr(), t.name.as_ptr());
    }
    copy_name(env, c"Mod_LoadCustomMaterial", t.name.as_mut_ptr(), name, t.name.len());
    t.basealpha = 1.0;
    t.basematerialflags = materialflags;
    t.supercontents = supercontents;
    t.offsetmapping = if *env.default_offsetmapping != 0.0 { dpoffsetmapping_technique_s::OFFSETMAPPING_DEFAULT } else { dpoffsetmapping_technique_s::OFFSETMAPPING_OFF };
    t.offsetscale = 1.0;
    t.offsetbias = 0.0;
    t.specularscalemod = 1.0;
    t.specularpowermod = 1.0;
    t.rtlightambient = 0.0;
    t.transparentsort = dptransparentsort_category_e::TRANSPARENTSORT_DISTANCE;
    // WHEN ADDING DEFAULTS HERE, REMEMBER TO PUT DEFAULTS IN ALL LOADERS
    // JUST GREP FOR "specularscalemod = 1".
    if *env.developer_extra != 0 {
        (env.dprintf)(c"^1Custom texture ^3\"%s\"\n".as_ptr(), t.name.as_ptr());
    }
    if !skinframe.is_null() {
        t.shaderpasses[0] = (env.createpass)(mempool, skinframe);
        t.materialshaderpass = t.shaderpasses[0];
    }
    // init the animation variables
    t.currentmaterialflags = t.basematerialflags;
    t.currentframe = texture;
    t.currentskinframe = skinframe;
    t.backgroundcurrentskinframe = null_mut();
}

/// `Mod_UnloadCustomMaterial`
///
/// # Safety
/// `env` as the engine sets it up, a texture made by [`xrs_models_loadmaterial`].
#[no_mangle]
pub unsafe extern "C" fn xrs_models_unloadmaterial(env: *const Env, texture: *mut texture_t, purgeskins: bool) {
    let env = &*env;
    let t = &mut *texture;
    for pass in &mut t.shaderpasses {
        if pass.is_null() {
            continue;
        }
        if purgeskins {
            for frame in (**pass).skinframes {
                if !frame.is_null() && !(*frame).base.is_null() {
                    (env.skinframe_purge)(frame);
                }
            }
        }
        (env.free)(*pass as *mut c_void);
        *pass = null_mut();
    }
    t.materialshaderpass = null_mut();
    t.currentskinframe = null_mut();
    t.backgroundcurrentskinframe = null_mut();
}
