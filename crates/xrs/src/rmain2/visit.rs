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

//! What is done with every entity the view sees: caching its animation, drawing it in the passes of a frame, finding
//! its water planes. Also sorting the entities, and the adaptation of the eye to the light around it.
//!
//! An entity is 800 bytes and its model far away, so the loops load both ahead.

use super::env::{bound, count, int, stat, value, Env};
use crate::shadow::{dot, length};
use crate::sys::{entity_render_t, model_t};
use crate::v4::prefetch;
use core::mem::offset_of;
use core::ptr::addr_of;

/// entities to load ahead: the entity first, and later, when it has arrived, what is needed of its model
const ENTITY_AHEAD: usize = 6;
const MODEL_AHEAD: usize = 2;

/// Calls `f` for each visible entity. What `f` calls may change any of the engine's variables, so they are read again
/// each time.
#[inline(always)]
unsafe fn each_visible(env: &Env, f: impl Fn(*mut entity_render_t)) {
    let visible = |i: usize| i < *env.numentities as usize && *(*env.viewcache).entityvisible.add(i) != 0;
    let entity = |i: usize| *(*env.entities).add(i);
    // the first ones have nobody before them to load them
    if *env.numentities > 0 {
        for i in (0..ENTITY_AHEAD).filter(|&i| visible(i)) {
            prefetch(addr_of!((*entity(i)).model));
        }
    }
    let mut i = 0;
    while (i as i64) < *env.numentities as i64 {
        if visible(i + ENTITY_AHEAD) {
            let e = entity(i + ENTITY_AHEAD);
            prefetch(e);
            prefetch(addr_of!((*e).model));
        }
        if visible(i + MODEL_AHEAD) {
            let model = (*entity(i + MODEL_AHEAD)).model;
            prefetch((model as *const u8).wrapping_add(offset_of!(model_t, Draw)));
        }
        if visible(i) {
            f(entity(i));
        }
        i += 1;
    }
}

/// `R_AnimCache_CacheVisibleEntities`
///
/// # Safety
/// `env` as the engine sets it up, this goes for all functions here.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_animcache(env: *const Env) {
    let env = &*env;
    each_visible(env, |e| {
        (env.animcache)(e, true, true);
    });
}

/// `R_DrawBrushModelsSky`: returns whether there is any sky
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_sky(env: *const Env) -> bool {
    let sky = core::cell::Cell::new(false);
    each_visible(&*env, |e| {
        if let Some(draw) = model(e).and_then(|m| m.DrawSky) {
            draw(e);
            sky.set(true);
        }
    });
    sky.get()
}

/// `R_DrawModels`
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_draw(env: *const Env) {
    let env = &*env;
    each_visible(env, |e| {
        count(env, stat::ENTITIES, 1);
        match model(e).and_then(|m| m.Draw) {
            Some(draw) => draw(e),
            None => (env.drawnomodel)(e),
        }
    });
}

/// `R_DrawModelsDepth`
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_depth(env: *const Env) {
    each_visible(&*env, |e| {
        if let Some(draw) = model(e).and_then(|m| m.DrawDepth) {
            draw(e);
        }
    });
}

/// `R_DrawModelsDebug`
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_debug(env: *const Env) {
    each_visible(&*env, |e| {
        if let Some(draw) = model(e).and_then(|m| m.DrawDebug) {
            draw(e);
        }
    });
}

/// `R_DrawModelsAddWaterPlanes`
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_waterplanes(env: *const Env) {
    each_visible(&*env, |e| {
        if let Some(add) = model(e).and_then(|m| m.DrawAddWaterPlanes) {
            add(e);
        }
    });
}

#[inline(always)]
unsafe fn model<'a>(e: *const entity_render_t) -> Option<&'a model_t> {
    (*e).model.as_ref()
}

/// `R_SortEntities`: entities with the same model and skin one after the other. In the C the order of equal ones is up
/// to qsort; here they keep the one they had.
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_sort(env: *const Env) {
    let n = *(*env).numentities;
    // sorting two never gains anything
    if n <= 2 {
        return;
    }
    let entities = core::slice::from_raw_parts_mut(*(*env).entities, n as usize);
    // the keys next to each other, so that comparing doesn't visit the entities again
    let mut keys: Vec<_> = entities.iter().map(|&e| ((*e).model as usize, (*e).skinnum, e)).collect();
    keys.sort_by_key(|&(model, skin, _)| (model, skin));
    for (e, key) in entities.iter_mut().zip(keys) {
        *e = key.2;
    }
}

/// LP_LIGHTMAP | LP_RTWORLD | LP_DYNLIGHT
const ALL_LIGHTS: i32 = 7;

/// `R_HDR_UpdateIrisAdaptation`: moves r_hdr_irisadaptation_value towards what suits the light around `point`
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_iris(env: *const Env, point: *const [f32; 3]) {
    let (env, point) = (&*env, *point);
    let var = env.r_hdr_irisadaptation_value;
    if int(env.r_hdr_irisadaptation) == 0 {
        if value(var) != 1.0 {
            (env.setcvar)(var, 1.0);
        }
        return;
    }
    let forward = (*env.view).view.forward;
    let mut brightness = 0.0f32;
    const AROUND: [[f32; 3]; 7] = [[0.0; 3], [-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0.0, 0.0, 1.0]];
    for offset in AROUND {
        let p: [f32; 3] = core::array::from_fn(|i| point[i] + offset[i] * value(env.r_hdr_irisadaptation_radius));
        let (mut ambient, mut diffuse, mut normal) = ([0.0f32; 3], [0.0f32; 3], [0.0f32; 3]);
        (env.lightpoint)(ambient.as_mut_ptr(), diffuse.as_mut_ptr(), normal.as_mut_ptr(), p.as_ptr(), ALL_LIGHTS, *env.lightmapintensity, *env.ambientintensity);
        let d = dot(&forward, &normal);
        brightness = (brightness as f64 + length(&ambient)) as f32;
        if d > 0.0 {
            brightness = (brightness as f64 + d as f64 * length(&diffuse)) as f32;
        }
    }
    brightness *= 1.0 / AROUND.len() as f32;
    brightness += 0.00001; // make sure it's never zero
    let goal = value(env.r_hdr_irisadaptation_multiplier) / brightness;
    let goal = bound(value(env.r_hdr_irisadaptation_minvalue), goal, value(env.r_hdr_irisadaptation_maxvalue));
    let mut current = value(var);
    if current < goal {
        let up = current as f64 + value(env.r_hdr_irisadaptation_fade_up) as f64 * *env.realframetime;
        current = if up < goal as f64 { up as f32 } else { goal };
    } else if current > goal {
        let down = current as f64 - value(env.r_hdr_irisadaptation_fade_down) as f64 * *env.realframetime;
        current = if down > goal as f64 { down as f32 } else { goal };
    }
    if ((value(var) - current) as f64).abs() > 0.0001f32 as f64 {
        (env.setcvar)(var, current);
    }
}
