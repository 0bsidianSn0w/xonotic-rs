// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Loops over all entities of the scene. An entity is 800 bytes, so they touch only what they need of each.

use super::env::{stat, Env};
use crate::sys::entity_render_t;
use crate::v4::prefetch;
use core::mem::{offset_of, size_of};

/// entities to load ahead
const AHEAD: usize = 4;

/// `animcache_*` of an entity, as words
const ANIMCACHE: usize = offset_of!(entity_render_t, animcache_vertex3f);
const ANIMCACHE_WORDS: usize = 15;
#[cfg(target_pointer_width = "64")]
const _: () = assert!(ANIMCACHE.is_multiple_of(8) && ANIMCACHE + ANIMCACHE_WORDS * 8 == offset_of!(entity_render_t, animcache_skeletaltransform3x4size) + 4);
const _: () = assert!(ANIMCACHE + ANIMCACHE_WORDS * 8 <= size_of::<entity_render_t>());

/// `R_AnimCache_ClearCache`: at the start of a frame no entity has cached vertices. Most have none anyway (only animated
/// models that were visible do), and those are not written to, which would only cost memory bandwidth.
///
/// # Safety
/// `env` as the engine sets it up.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_animcache_clear(env: *const Env) {
    let entities = (*env).scene();
    let cache = |e: *mut entity_render_t| (e as *mut u8).wrapping_add(ANIMCACHE) as *mut [u64; ANIMCACHE_WORDS];
    for (i, &e) in entities.iter().enumerate() {
        if let Some(&e) = entities.get(i + AHEAD) {
            prefetch(cache(e));
            prefetch(cache(e).cast::<u64>().wrapping_add(ANIMCACHE_WORDS - 1));
        }
        let cache = cache(e);
        if (*cache).iter().fold(0, |all, w| all | w) != 0 {
            *cache = [0; ANIMCACHE_WORDS];
        }
    }
}

/// `R_AnimCache_CacheVisibleEntities`
///
/// # Safety
/// `env` as the engine sets it up.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_animcache_visible(env: *const Env) {
    let env = &*env;
    let visible = *env.entityvisible;
    for (i, &e) in env.scene().iter().enumerate() {
        // an entity without a model has nothing to cache
        if *visible.add(i) != 0 && !(*e).model.is_null() {
            (env.animcache)(e, true, true);
        }
    }
}

/// `R_DrawModelDecals`: ages all decals, makes those that wait for it, and draws the ones on visible entities.
///
/// # Safety
/// `env` as the engine sets it up.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_decals(env: *const Env) {
    let env = &*env;
    let world = *env.worldentity;
    let entities = env.scene();
    let count = |e: *const entity_render_t| (*e).decalsystem.numdecals;

    // Few entities have decals. As long as no new ones are made, the first loop can count what is left, and the loops
    // after it can be left out if that is nothing.
    (env.decals_fade)(world);
    let mut onentities = 0i32;
    for (i, &e) in entities.iter().enumerate() {
        if let Some(&e) = entities.get(i + AHEAD) {
            prefetch(&raw const (*e).decalsystem.numdecals);
        }
        if count(e) != 0 {
            (env.decals_fade)(e);
            onentities = onentities.wrapping_add(count(e));
        }
    }
    if *env.decals_queued > 0 {
        (env.decals_splat)();
        onentities = entities.iter().fold(0, |n, &e| n.wrapping_add(count(e)));
    }
    let total = env.stats.add(stat::TOTALDECALS);
    *total = (*total).wrapping_add(count(world)).wrapping_add(onentities);

    if *env.r_showsurfaces != 0 || *env.r_drawdecals == 0 {
        return;
    }
    (env.decals_draw)(world);
    if onentities == 0 {
        return;
    }
    let visible = *env.entityvisible;
    for (i, &e) in entities.iter().enumerate() {
        if *visible.add(i) != 0 && count(e) != 0 {
            (env.decals_draw)(e);
        }
    }
}
