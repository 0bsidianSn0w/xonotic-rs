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

//! `Mod_GenerateLightmaps`: computes the lightmaps, the vertex colors and the light grid of a map from its realtime
//! lights (the mod_generatelightmaps command).
//!
//! - [`mesh`]: gives each triangle vertices of its own and finds the axis it is seen along
//! - [`lights`]: the lights with their shadows as trees
//! - [`sample`]: the light at a point
//! - [`atlas`]: places the triangles in lightmaps and computes the pixels
//!
//! The engine's variables and functions are in [`env::Env`], one constant record in model_shared.c.

pub mod atlas;
pub mod env;
pub mod lights;
pub mod mesh;
pub mod sample;

use crate::sys::model_t;
use env::Env;

/// `Mod_GenerateLightmaps`
///
/// # Safety
/// `env` as the engine sets it up, a map that is loaded, with normals.
#[no_mangle]
pub unsafe extern "C" fn xrs_lightgen(env: *const Env, model: *mut model_t) {
    let env = &*env;
    let offsets = sample::Offsets::new(env);
    atlas::destroy_lightmaps(env, &mut *model);
    mesh::unweld(env, &mut *model);
    let triangles = mesh::triangles(env, &*model);
    let lights = lights::Lights::new(env, &*model);
    let sampler = sample::Sampler { env, lights: &lights, offsets: &offsets };
    if *env.nolightmaps == 0 {
        atlas::create_lightmaps(env, model, triangles, &sampler);
    }
    sampler.vertex_colors(&mut *model);
    sampler.light_grid(&mut *model);
    lights.destroy(env);
    if !triangles.is_null() {
        (env.free)(triangles as *mut _);
    }
}
