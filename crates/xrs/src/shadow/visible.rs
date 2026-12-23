// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c (R_CanSeeBox, R_View_UpdateEntityVisible) and engine/r_shadow.c (R_Shadow_PrepareLight) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What can be seen: boxes tested by random traces, the visible entities, the entities a light touches.

use super::simd::{prefetch, V4};
use super::*;
use crate::sys::{entity_render_t, model_t, modtype_e};
use core::ffi::c_int;

extern "C" {
    fn rand() -> c_int;
}
#[cfg(windows)]
const RAND_MAX: f64 = 32767.0;
#[cfg(not(windows))]
const RAND_MAX: f64 = 2147483647.0;

/// `lhrandom`: a random number between, not including, `lo` and `hi`
#[inline]
unsafe fn lhrandom(lo: f32, hi: f32) -> f32 {
    ((rand() as f64 + 0.5) / (RAND_MAX + 1.0) * (hi - lo) as f64 + lo as f64) as f32
}

/// A trace from `start` to `end` against everything that hides entities; `cached`: through the trace cache. Sets
/// where it ended.
pub type SeeTrace = unsafe extern "C" fn(start: *const f32, end: *const f32, cached: bool, endpos: *mut [f64; 3]);

/// What R_CanSeeBox takes from globals (`xrs_cansee_t`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CanSee {
    /// the world, may be null
    pub model: *mut model_t,
    pub trace: SeeTrace,
    /// r_refdef.view.usevieworiginculling: not in portal, reflection or isometric views
    pub usevieworigin: i32,
    /// r_cullentities_trace_entityocclusion: use `trace`, not the world's own line of sight test
    pub entityocclusion: i32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<CanSee>() == 24);

/// The r_*_trace_* settings of one caller.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SeeSettings {
    /// random traces, for something seen before or not
    pub samples: i32,
    pub tempsamples: i32,
    pub eyejitter: f32,
    pub enlarge: f32,
    pub expand: f32,
    pub pad: f32,
    /// seconds something stays visible after a trace got through
    pub delay: f32,
}
const _: () = assert!(core::mem::size_of::<SeeSettings>() == 28);

/// the center and corners, as fractions of the box
const POSITIONS: [Vec3; 9] = [
    [0.5, 0.5, 0.5],
    [0.0, 0.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.0, 1.0, 0.0],
    [0.0, 1.0, 1.0],
    [1.0, 0.0, 0.0],
    [1.0, 0.0, 1.0],
    [1.0, 1.0, 0.0],
    [1.0, 1.0, 1.0],
];

/// R_CanSeeBox: whether a trace from around `eye` reaches the box: the center or corners first, then `numsamples`
/// random pairs of points. The rand() calls are the C's: start x y z, end x y z per sample, until one gets through.
///
/// # Safety
/// `c` valid, the vectors 3 floats.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_canseebox(c: *const CanSee, numsamples: i32, eyejitter: f32, enlarge: f32, expand: f32, pad: f32, eye: *const Vec3, mins: *const Vec3, maxs: *const Vec3) -> bool {
    can_see_box(&*c, numsamples, &SeeSettings { samples: 0, tempsamples: 0, eyejitter, enlarge, expand, pad, delay: 0.0 }, &*eye, &*mins, &*maxs)
}

pub(super) unsafe fn can_see_box(c: &CanSee, numsamples: i32, s: &SeeSettings, eye: &Vec3, entmins: &Vec3, entmaxs: &Vec3) -> bool {
    // -1 samples skips the test, for things that would flicker
    if numsamples < 0 || c.usevieworigin == 0 {
        return true;
    }
    let sight = if c.model.is_null() { None } else { (*c.model).brush.TraceLineOfSight };
    if c.entityocclusion == 0 && sight.is_none() {
        return true;
    }

    let vec = |f: &dyn Fn(usize) -> f32| -> Vec3 { [f(0), f(1), f(2)] };
    let eyemins = vec(&|i| eye[i] - s.eyejitter);
    let eyemaxs = vec(&|i| eye[i] + s.eyejitter);
    let mins = vec(&|i| (s.enlarge + 1.0) * entmins[i] - s.enlarge * entmaxs[i] - s.expand);
    let maxs = vec(&|i| (s.enlarge + 1.0) * entmaxs[i] - s.enlarge * entmins[i] + s.expand);
    if overlap(&mins, &maxs, &eyemins, &eyemaxs) {
        return true;
    }
    // where a trace has to end
    let padmins = mins.map(|v| v - s.pad);
    let padmaxs = maxs.map(|v| v + s.pad);

    let sees = |start: &Vec3, end: &Vec3, cached: bool| -> bool {
        if c.entityocclusion != 0 {
            let mut p = [0.0f64; 3];
            (c.trace)(start.as_ptr(), end.as_ptr(), cached, &mut p);
            (0..3).all(|i| p[i] <= padmaxs[i] as f64 && p[i] >= padmins[i] as f64)
        } else {
            sight.is_some_and(|f| f(c.model, start.as_ptr(), end.as_ptr(), padmins.as_ptr(), padmaxs.as_ptr()))
        }
    };
    if c.entityocclusion != 0 {
        // the eye and these don't jitter, so the trace cache can answer
        for p in &POSITIONS {
            if sees(eye, &vec(&|i| mins[i] + (maxs[i] - mins[i]) * p[i]), true) {
                return true;
            }
        }
    } else if sees(eye, &vec(&|i| 0.5 * mins[i] + 0.5 * maxs[i]), false) {
        return true;
    }
    for _ in 0..numsamples {
        let start = [lhrandom(eyemins[0], eyemaxs[0]), lhrandom(eyemins[1], eyemaxs[1]), lhrandom(eyemins[2], eyemaxs[2])];
        let end = [lhrandom(mins[0], maxs[0]), lhrandom(mins[1], maxs[1]), lhrandom(mins[2], maxs[2])];
        if sees(&start, &end, false) {
            return true;
        }
    }
    false
}

const RENDER_VIEWMODEL: i32 = 4;
const RENDER_EXTERIORMODEL: i32 = 8;
const RENDER_WORLDOBJECT: i32 = 64;
const RENDER_SHADOW: i32 = 65536;
const RENDER_LIGHT: i32 = 131072;
const RENDER_NOSELFSHADOW: i32 = 262144;
const RENDER_NODEPTHTEST: i32 = 1048576;
const SPR_LABEL: i32 = 5;
const SPR_LABEL_SCALE: i32 = 6;

/// entities to load ahead: they are 800 bytes each, anywhere in memory
const AHEAD: usize = 4;

/// Loads what the loops below read of the entity some places ahead.
#[inline(always)]
unsafe fn prefetch_entity(entities: &[*mut entity_render_t], i: usize) {
    if let Some(&e) = entities.get(i + AHEAD) {
        prefetch(&raw const (*e).mins);
        prefetch(&raw const (*e).flags);
    }
}

/// What R_View_UpdateEntityVisible takes from globals (`xrs_entityvisible_t`).
#[repr(C)]
pub struct EntityVisible {
    pub entities: *const *mut entity_render_t,
    /// a byte per entity
    pub visible: *mut u8,
    pub view: *const View,
    /// the world if it can check visibility and r_novis is off, else null
    pub world: *mut model_t,
    pub leafvisible: *const u8,
    pub realtime: f64,
    pub numentities: i32,
    /// RENDER_* flags of entities not drawn in this view
    pub rendermask: i32,
    pub world_novis: i32,
    pub trippy: i32,
    /// r_cullentities_trace
    pub cullbytrace: i32,
    pub see: SeeSettings,
    pub cansee: CanSee,
}
#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<EntityVisible>() == 120 && offset_of!(EntityVisible, realtime) == 40);
    assert!(offset_of!(EntityVisible, see) == 68 && offset_of!(EntityVisible, cansee) == 96);
};

/// R_View_UpdateEntityVisible: which entities are on screen, touch a visible leaf and, with r_cullentities_trace,
/// were reached by a trace lately.
///
/// # Safety
/// `v` valid with everything it points to.
#[no_mangle]
pub unsafe extern "C" fn xrs_view_entityvisible(v: *const EntityVisible) {
    let v = &*v;
    let n = v.numentities.max(0) as usize;
    if n == 0 {
        return;
    }
    let entities = core::slice::from_raw_parts(v.entities, n);
    let visible = core::slice::from_raw_parts_mut(v.visible, n);
    let view = &*v.view;
    let planes = if v.trippy != 0 { &[] } else { view.planes() };
    let touches = if v.world.is_null() { None } else { (*v.world).brush.BoxTouchingVisibleLeafs };

    for (i, &e) in entities.iter().enumerate() {
        prefetch_entity(entities, i);
        let ent = &*e;
        visible[i] = (|| {
            if touches.is_some() && v.world_novis != 0 && ent.flags & RENDER_VIEWMODEL == 0 {
                return false;
            }
            if ent.flags & v.rendermask != 0 {
                return false;
            }
            if cull_box(&ent.mins, &ent.maxs, planes, FRUSTUM_NEAR) {
                // labels keep their size on screen, the box doesn't say how large they are
                let label = !ent.model.is_null() && matches!((*ent.model).type_, modtype_e::mod_sprite) && matches!((*ent.model).sprite.sprnum_type, SPR_LABEL | SPR_LABEL_SCALE);
                if !label {
                    return false;
                }
            }
            match touches {
                Some(f) if ent.flags & (RENDER_NODEPTHTEST | RENDER_WORLDOBJECT | RENDER_VIEWMODEL) == 0 => f(v.world, v.leafvisible, ent.mins.as_ptr(), ent.maxs.as_ptr()) != 0,
                _ => true,
            }
        })() as u8;
    }

    if v.cullbytrace == 0 {
        return;
    }
    for (i, &e) in entities.iter().enumerate() {
        if visible[i] == 0 {
            continue;
        }
        let ent = &mut *e;
        if ent.flags & (RENDER_VIEWMODEL | RENDER_WORLDOBJECT | RENDER_NODEPTHTEST) != 0 || (!ent.model.is_null() && (*ent.model).name[0] == b'*' as _) {
            continue;
        }
        let samples = if ent.last_trace_visibility == 0.0 { v.see.tempsamples } else { v.see.samples };
        if can_see_box(&v.cansee, samples, &v.see, &view.origin, &ent.mins, &ent.maxs) {
            ent.last_trace_visibility = v.realtime;
        }
        if ent.last_trace_visibility < v.realtime - v.see.delay as f64 {
            visible[i] = 0;
        }
    }
}

/// What the entity loop of R_Shadow_PrepareLight reads and writes (`xrs_lightentities_t`).
#[repr(C)]
pub struct LightEntities {
    pub entities: *const *mut entity_render_t,
    /// r_refdef.viewcache.entityvisible
    pub visible: *const u8,
    /// the world, null if there is none
    pub world: *mut model_t,
    /// the leafs the light reaches
    pub leafpvs: *const u8,
    /// room for `numentities` each: entities to light and to cast shadows, without and with RENDER_NOSELFSHADOW
    pub lights: [*mut *mut entity_render_t; 2],
    pub shadows: [*mut *mut entity_render_t; 2],
    pub numlights: [i32; 2],
    pub numshadows: [i32; 2],
    pub numentities: i32,
    pub trippy: i32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<LightEntities>() == 88 && core::mem::offset_of!(LightEntities, numlights) == 64);

/// The entities a light shines on and those that can cast a shadow from it onto something visible.
///
/// # Safety
/// `s` valid with everything it points to, `light` valid with `cached_cull*` and `cached_frustumplanes` set.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_lightentities(s: *mut LightEntities, light: *const rtlight_t) {
    let s = &mut *s;
    let light = &*light;
    s.numlights = [0; 2];
    s.numshadows = [0; 2];
    let n = s.numentities.max(0) as usize;
    if n == 0 {
        return;
    }
    let entities = core::slice::from_raw_parts(s.entities, n);
    let planes = if s.trippy != 0 { &[] } else { light_planes(light) };
    let touches = if s.world.is_null() { None } else { (*s.world).brush.BoxTouchingLeafPVS };
    let push = |lists: &[*mut *mut entity_render_t; 2], counts: &mut [i32; 2], k: bool, e: *mut entity_render_t| {
        *lists[k as usize].add(counts[k as usize] as usize) = e;
        counts[k as usize] += 1;
    };
    let (lightmins, lightmaxs) = (V4::load3(light.cached_cullmins.as_ptr()), V4::load3(light.cached_cullmaxs.as_ptr()));
    for (i, &e) in entities.iter().enumerate() {
        prefetch_entity(entities, i);
        let ent = &*e;
        // the fourth lanes are what follows in the entity, and not looked at
        let (mins, maxs) = (V4::load((&raw const ent.mins).cast()), V4::load((&raw const ent.maxs).cast()));
        if mins.le(lightmaxs).bits() & lightmins.le(maxs).bits() & 7 != 7 || cull_box(&ent.mins, &ent.maxs, planes, -1) || ent.model.is_null() {
            continue;
        }
        let model = &*ent.model;
        let lit = *s.visible.add(i) != 0 && model.DrawLight.is_some() && ent.flags & RENDER_LIGHT != 0;
        if !lit && ent.flags & RENDER_SHADOW == 0 {
            continue;
        }
        if touches.is_some_and(|f| f(s.world, s.leafpvs, ent.mins.as_ptr(), ent.maxs.as_ptr()) == 0) {
            continue;
        }
        if lit {
            push(&s.lights, &mut s.numlights, ent.flags & RENDER_NOSELFSHADOW != 0, e);
        }
        if ent.flags & RENDER_SHADOW != 0 && model.DrawShadowMap.is_some() {
            // an entity at the light is what emits it, it must not cast a shadow
            let m = &ent.matrix.m;
            let d = sub(&[m[0][3], m[1][3], m[2][3]], &light.shadoworigin);
            if dot(&d, &d) as f64 > 0.1 {
                // exterior models cast onto world and entities, but not onto the gun (which is RENDER_NOSELFSHADOW)
                push(&s.shadows, &mut s.numshadows, ent.flags & (RENDER_NOSELFSHADOW | RENDER_EXTERIORMODEL) != 0, e);
            }
        }
    }
}
