// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c (R_Shadow_DrawLightShadowMaps, R_Shadow_DrawLight, R_Shadow_SetupEntityLight and what they call) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The orthographic shadow view of r_shadows 2: one direction for all models, centered in front of the view.
//! Drawing a light prepared by `prepare`: what is rendered into which of its shadow maps, then what it shines on.

use super::*;
use crate::material::env::RSurface;
use crate::sys::{entity_render_t, model_t};
use core::ffi::c_int;
use core::ptr::{null, null_mut};

/// What drawing a light reads of the engine, and the engine functions it calls (`xrs_lightdraw_t`).
#[repr(C)]
pub struct LightDraw {
    pub surface: *mut RSurface,
    pub view: *const View,
    pub world: *mut model_t,
    pub worldentity: *mut entity_render_t,
    /// matrix_attenuationxyz, matrix_attenuationz
    pub attenuationxyz: *const Matrix4x4,
    pub attenuationz: *const Matrix4x4,
    /// r_shadow_buffer_surfacesides
    pub surfacesides: *mut u8,
    /// room for MAX_EDICTS bytes each
    pub entitysides: [*mut u8; 2],
    /// R_Shadow_ScissorForBBox: sets the scissor rectangle, true if the box is off screen
    pub scissor: unsafe extern "C" fn(*const f32, *const f32) -> bool,
    /// RSurf_ActiveModelEntity
    pub activate: unsafe extern "C" fn(*const entity_render_t, bool, bool, bool),
    /// R_Shadow_RenderMode_ActiveLight
    pub activelight: unsafe extern "C" fn(*const rtlight_t),
    /// R_Shadow_RenderMode_ShadowMap: side, size, x, y
    pub shadowmap: unsafe extern "C" fn(c_int, c_int, c_int, c_int),
    /// R_Shadow_DrawWorldShadow_ShadowMap
    pub worldshadow: unsafe extern "C" fn(c_int, *mut c_int, *const u8, *const u8),
    /// R_Shadow_RenderMode_Lighting: transparent, shadowmapping, noselfshadowpass
    pub lighting: unsafe extern "C" fn(bool, bool, bool),
    /// R_Shadow_RenderMode_VisibleLighting
    pub visiblelighting: unsafe extern "C" fn(bool),
    /// R_Shadow_RenderMode_DrawDeferredLight
    pub deferredlight: unsafe extern "C" fn(bool),
    pub nearclip: f64,
    pub farclip: f64,
    /// r_shadow_shadowmapborder
    pub border: c_int,
    /// a compiled light has its shadow meshes: r_shadow_realtime_world_compile and _compileshadow
    pub compiledshadows: bool,
    /// r_shadow_shadowmode is R_SHADOW_SHADOWMODE_SHADOWMAP2D
    pub shadowmapping: bool,
    /// r_shadow_usingdeferredprepass
    pub deferred: bool,
    /// r_showlighting, where it is allowed
    pub showlighting: bool,
}
#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<LightDraw>() == 160 && offset_of!(LightDraw, scissor) == 72);
    assert!(offset_of!(LightDraw, nearclip) == 136 && offset_of!(LightDraw, border) == 152 && offset_of!(LightDraw, showlighting) == 159);
};

/// a slice of an entity list of a light, which is null if it is empty
unsafe fn list<'a>(p: *mut *mut entity_render_t, n: c_int) -> &'a [*mut entity_render_t] {
    if n <= 0 {
        &[]
    } else {
        core::slice::from_raw_parts(p, n as usize)
    }
}

/// the range of `modelsurfaces_sorted` that is this (sub)model
unsafe fn surfaces(m: &model_t) -> (c_int, *mut c_int) {
    (m.submodelsurfaces_end - m.submodelsurfaces_start, m.modelsurfaces_sorted.wrapping_offset(m.submodelsurfaces_start as isize))
}

/// R_Shadow_DrawLightShadowMaps: renders the sides of the shadow map cube that something lit and on screen is on.
///
/// # Safety
/// `d` valid with everything it points to, `light` prepared in this frame.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_drawlightshadowmaps(d: *const LightDraw, light: *mut rtlight_t) {
    let d = &*d;
    if !(*light).draw || !(*light).castshadows {
        return;
    }
    // no room in the atlas
    if (*light).shadowmapatlassidesize == 0 {
        (*light).castshadows = false;
        return;
    }
    if (d.scissor)((*light).cached_cullmins.as_ptr(), (*light).cached_cullmaxs.as_ptr()) {
        return;
    }
    (d.activelight)(light);
    let l = &*light;
    let size = l.shadowmapatlassidesize;
    let bias = d.border as f32 / (size - d.border) as f32;
    let numsurfaces = l.cached_numsurfaces;

    // which sides can get a shadow, and which cast one
    let mut surfacesides = null_mut();
    let (mut casters, mut receivers) = (0, 0);
    if numsurfaces != 0 {
        if l.compiled != 0 && d.compiledshadows {
            casters = l.static_shadowmap_casters;
            receivers = l.static_shadowmap_receivers;
        } else {
            surfacesides = d.surfacesides;
            casters = xrs_shadow_surfacesides((*d.world).data_surfaces, l.cached_surfacelist, numsurfaces, surfacesides, worldtolight(l), bias);
            receivers = casters;
        }
    }
    let sides = |list: *mut *mut entity_render_t, n, out, mask| xrs_shadow_entitysides(list, n, out, mask, worldtolight(l), bias);
    receivers = sides(l.cached_lightentities, l.cached_numlightentities, null_mut(), receivers);
    receivers = sides(l.cached_lightentities_noselfshadow, l.cached_numlightentities_noselfshadow, null_mut(), receivers);
    receivers &= xrs_shadow_frustumsides(l, d.view, size as f32, d.border as f32, d.nearclip, d.farclip);
    if receivers == 0 {
        return;
    }
    casters = sides(l.cached_shadowentities, l.cached_numshadowentities, d.entitysides[0], casters);
    casters = sides(l.cached_shadowentities_noselfshadow, l.cached_numshadowentities_noselfshadow, d.entitysides[1], casters);
    casters &= receivers;

    let entities = [list(l.cached_shadowentities, l.cached_numshadowentities), list(l.cached_shadowentities_noselfshadow, l.cached_numshadowentities_noselfshadow)];
    // a second set of maps, for what doesn't shadow itself, is without the entities that don't
    for noself in 0..1 + !entities[1].is_empty() as usize {
        for side in (0..6).filter(|side| casters & 1 << side != 0) {
            (d.shadowmap)(side, size, l.shadowmapatlasposition[0] + size * 2 * noself as c_int, l.shadowmapatlasposition[1]);
            if numsurfaces != 0 {
                (d.worldshadow)(numsurfaces, l.cached_surfacelist, l.cached_shadowtrispvs, surfacesides);
            }
            for (list, sides) in entities.iter().zip(d.entitysides).take(2 - noself) {
                for (i, &e) in list.iter().enumerate() {
                    if *sides.add(i) as c_int & 1 << side != 0 {
                        entity_shadow(d, light, side, e);
                    }
                }
            }
        }
    }
}

fn worldtolight(l: &rtlight_t) -> *const Matrix4x4 {
    (&raw const l.matrix_worldtolight).cast()
}

/// R_Shadow_DrawEntityShadow: the light in the space of the entity
unsafe fn entity_shadow(d: &LightDraw, light: *const rtlight_t, side: c_int, e: *mut entity_render_t) {
    (d.activate)(e, false, false, false);
    let inverse = &*(&raw const (*e).inversematrix).cast::<Matrix4x4>();
    let origin = inverse.transform(&(*light).shadoworigin);
    let radius = (*light).radius / (*e).scale;
    let model = &*(*e).model;
    let (num, list) = surfaces(model);
    if let Some(draw) = model.DrawShadowMap {
        let (mins, maxs) = (origin.map(|v| v - radius), origin.map(|v| v + radius));
        draw(side, e, origin.as_ptr(), null(), radius, num, list, null(), mins.as_ptr(), maxs.as_ptr());
    }
    (*d.surface).entity = null_mut();
}

/// Sets the matrices that depend on `rsurface.entitytolight`.
unsafe fn attenuation(rs: *mut RSurface, xyz: *const Matrix4x4, z: *const Matrix4x4) {
    (*rs).s.entitytoattenuationxyz = (*xyz).concat(&(*rs).s.entitytolight);
    (*rs).s.entitytoattenuationz = (*z).concat(&(*rs).s.entitytolight);
}

/// R_Shadow_SetupEntityLight after RSurf_ActiveModelEntity: the active light in the space of the entity.
///
/// # Safety
/// `rs` is `rsurface`, with a light active; `e` valid; `xyz` and `z` are matrix_attenuationxyz and matrix_attenuationz.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_entitylight(rs: *mut RSurface, e: *const entity_render_t, xyz: *const Matrix4x4, z: *const Matrix4x4) {
    let light = (*rs).s.rtlight.cast::<rtlight_t>();
    (*rs).s.entitytolight = (*worldtolight(&*light)).concat(&*(&raw const (*e).matrix).cast());
    attenuation(rs, xyz, z);
    (*rs).s.entitylightorigin = (*(&raw const (*e).inversematrix).cast::<Matrix4x4>()).transform(&(*light).shadoworigin);
}

/// R_Shadow_DrawEntityLight
unsafe fn entity_light(d: &LightDraw, e: *mut entity_render_t) {
    let model = (*e).model;
    let Some(draw) = (*model).DrawLight else {
        return;
    };
    (d.activate)(e, true, true, false);
    xrs_shadow_entitylight(d.surface, e, d.attenuationxyz, d.attenuationz);
    let (num, list) = surfaces(&*model);
    draw(e, num, list, null());
    (*d.surface).entity = null_mut();
}

/// R_Shadow_DrawWorldLight
unsafe fn world_light(d: &LightDraw, light: *const rtlight_t) {
    let Some(draw) = (*d.world).DrawLight else {
        return;
    };
    (d.activate)(d.worldentity, false, false, false);
    let rs = d.surface;
    // the world is where it is
    (*rs).s.entitytolight = *worldtolight(&*light);
    attenuation(rs, d.attenuationxyz, d.attenuationz);
    (*rs).s.entitylightorigin = (*light).shadoworigin;
    draw(d.worldentity, (*light).cached_numsurfaces, (*light).cached_surfacelist, (*light).cached_lighttrispvs);
    (*rs).entity = null_mut();
}

/// R_Shadow_DrawLight: adds the light to everything it reaches.
///
/// # Safety
/// As `xrs_shadow_drawlightshadowmaps`.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_drawlight(d: *const LightDraw, light: *const rtlight_t) {
    let d = &*d;
    if !(*light).draw || (d.scissor)((*light).cached_cullmins.as_ptr(), (*light).cached_cullmaxs.as_ptr()) {
        return;
    }
    (d.activelight)(light);
    let l = &*light;
    let world = l.cached_numsurfaces != 0;
    let entities = list(l.cached_lightentities, l.cached_numlightentities);
    let noself = list(l.cached_lightentities_noselfshadow, l.cached_numlightentities_noselfshadow);
    let draw = |world: bool, lists: &[&[*mut entity_render_t]]| {
        if world {
            world_light(d, light);
        }
        for &e in lists.iter().copied().flatten() {
            entity_light(d, e);
        }
    };
    let any = world || !entities.is_empty() || !noself.is_empty();
    if d.showlighting && any {
        (d.visiblelighting)(false);
        draw(world, &[entities, noself]);
    }
    let shadows = l.castshadows && d.shadowmapping;
    if shadows {
        if world || !entities.is_empty() {
            (d.lighting)(false, true, false);
            draw(world, &[entities]);
        }
        // these have shadow maps of their own
        if !noself.is_empty() {
            (d.lighting)(false, true, true);
            draw(false, &[noself]);
        }
    } else {
        (d.lighting)(false, false, false);
        draw(world, &[entities, noself]);
    }
    // the deferred renderer lights a box, and only transparent surfaces were lit above
    if d.deferred {
        (d.deferredlight)(shadows);
    }
}
