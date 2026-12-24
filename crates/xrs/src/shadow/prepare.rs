// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c (R_Shadow_PrepareLight, R_Shadow_PrepareLights) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The lights of a frame: which are worth drawing, what each one lights and what casts shadows in it.

use super::simd::prefetch;
use super::visible::can_see_box;
use super::*;
use crate::sys::{dlight_t, entity_render_t, model_t, rtexture_t};
use core::ffi::{c_char, c_int, c_void};
use core::mem::size_of;
use core::ptr::{null, null_mut};

/// Below this a color doesn't show.
const DARK: f32 = 1.0 / 1048576.0;
/// `MAX_SCENELIGHTS`
const MAX_SCENELIGHTS: i32 = 65536;

/// What R_Shadow_PrepareLight reads of the engine, and the engine functions it calls (`xrs_lightframe_t`).
#[repr(C)]
pub struct LightFrame {
    pub view: *const View,
    pub entities: *const *mut entity_render_t,
    /// a byte per entity
    pub entityvisible: *const u8,
    /// the world, null if there is none
    pub world: *mut model_t,
    pub worldentity: *mut entity_render_t,
    /// a byte per leaf
    pub leafvisible: *const u8,
    /// r_refdef.scene.rtlightstylevalue and lightstylevalue, 256 each
    pub rtstylevalue: *const f32,
    /// 256 is full brightness here
    pub stylevalue: *const u16,
    /// r_refdef.stats[r_stat_lights]
    pub stat_lights: *mut c_int,
    pub whitecube: *mut rtexture_t,
    /// where GetLightInfo writes: r_shadow_buffer_*
    pub leaflist: *mut c_int,
    pub leafpvs: *mut u8,
    pub surfacelist: *mut c_int,
    pub surfacepvs: *mut u8,
    pub shadowtrispvs: *mut u8,
    pub lighttrispvs: *mut u8,
    pub visitingleafpvs: *mut u8,
    /// room for MAX_EDICTS entities each: to light and to cast shadows, without and with RENDER_NOSELFSHADOW
    pub lights: [*mut *mut entity_render_t; 2],
    pub shadows: [*mut *mut entity_render_t; 2],
    /// R_RTLight_Compile
    pub compilelight: unsafe extern "C" fn(*mut rtlight_t),
    /// R_GetCubemap
    pub getcubemap: unsafe extern "C" fn(*const c_char) -> *mut rtexture_t,
    /// R_AnimCache_GetEntity
    pub animate: unsafe extern "C" fn(*mut entity_render_t, bool, bool) -> bool,
    /// R_FrameData_Store: a copy that lives until the end of the frame
    pub store: unsafe extern "C" fn(usize, *mut c_void) -> *mut c_void,
    pub realtime: f64,
    pub numentities: c_int,
    /// r_shadow_lightintensityscale
    pub intensityscale: f32,
    /// r_shadow_shadowmapping_precision and _minsize, r_shadow_shadowmapmaxsize, r_shadow_shadowmapborder
    pub precision: f32,
    pub minsize: c_int,
    pub maxsize: c_int,
    pub border: c_int,
    pub trippy: c_int,
    /// r_shadow_realtime_world_compile
    pub compile: c_int,
    /// r_shadow_culllights_pvs, r_shadow_culllights_trace
    pub cullpvs: c_int,
    pub culltrace: c_int,
    /// r_shadow_bouncegrid, r_shadow_bouncegrid_static
    pub bouncegrid: c_int,
    pub bouncegridstatic: c_int,
    pub see: SeeSettings,
    pub cansee: CanSee,
    /// R_Shadow_ShadowMappingEnabled()
    pub shadowmapping: bool,
    /// r_shadow_usingdeferredprepass
    pub deferred: bool,
    /// r_refdef.scene.rtworldshadows, rtdlightshadows
    pub worldshadows: bool,
    pub dlightshadows: bool,
}
#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<LightFrame>() == 320 && offset_of!(LightFrame, lights) == 136 && offset_of!(LightFrame, realtime) == 200);
    assert!(offset_of!(LightFrame, see) == 256 && offset_of!(LightFrame, cansee) == 288 && offset_of!(LightFrame, shadowmapping) == 312);
};

/// the squared length of a color
#[inline(always)]
fn length2(v: &Vec3) -> f32 {
    dot(v, v)
}

/// The value of a light style, 1 for lights without (style -1) and styles there can't be.
#[inline(always)]
unsafe fn style_value<T: Copy + Into<f32>>(values: *const T, style: c_int) -> f32 {
    if (0..256).contains(&style) {
        (*values.add(style as usize)).into()
    } else {
        1.0
    }
}

/// R_Shadow_PrepareLight: sets `draw` if the light shows in this frame, and everything cached_* for drawing it.
///
/// # Safety
/// `f` valid with everything it points to, `light` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_preparelight(f: *const LightFrame, light: *mut rtlight_t) {
    prepare(&*f, light)
}

/// What a light reaches of the world, in the light's own arrays or the shared buffers of the frame.
struct WorldLit {
    numleafs: c_int,
    leaflist: *const c_int,
    leafpvs: *const u8,
    numsurfaces: c_int,
    surfacelist: *mut c_int,
    shadowtrispvs: *mut u8,
    lighttrispvs: *mut u8,
}

// `light` stays a raw pointer here: the engine functions called in between write to it, too
unsafe fn prepare(f: &LightFrame, light: *mut rtlight_t) {
    if !reset_and_cull(f, light) {
        return;
    }
    let Some(lit) = world_lit(f, light) else {
        return;
    };
    // the light has to reach a visible leaf
    if lit.numleafs > 0 && !(0..lit.numleafs as usize).any(|i| *f.leafvisible.offset(*lit.leaflist.add(i) as isize) != 0) {
        return;
    }

    let mut e = LightEntities {
        entities: f.entities,
        visible: f.entityvisible,
        world: f.world,
        leafpvs: lit.leafpvs,
        lights: f.lights,
        shadows: f.shadows,
        numlights: [0; 2],
        numshadows: [0; 2],
        numentities: f.numentities,
        trippy: f.trippy,
    };
    xrs_shadow_lightentities(&mut e, light);
    if lit.numsurfaces + e.numlights[0] + e.numlights[1] == 0 {
        return;
    }
    *f.stat_lights += 1;
    (*light).draw = true;

    // without shadows their casters needn't be animated
    let shadows = if (*light).isstatic != 0 { f.worldshadows } else { f.dlightshadows };
    let castshadows = lit.numsurfaces + e.numshadows[0] + e.numshadows[1] > 0 && (*light).shadow != 0 && shadows;
    if !castshadows {
        e.numshadows = [0; 2];
    }
    (*light).castshadows = castshadows;
    for k in 0..2 {
        for i in 0..e.numshadows[k] as usize {
            (f.animate)(*e.shadows[k].add(i), false, false);
        }
    }

    // Entities that don't shadow themselves need shadow maps of their own. They are treated as the others if nothing
    // such is lit (or the deferred renderer is on, which can't do it), or nothing such casts a shadow.
    if e.numshadows[1] > 0 && (e.numlights[1] == 0 || f.deferred) {
        append(&e.shadows, &mut e.numshadows);
    }
    if e.numlights[1] > 0 && e.numshadows[1] == 0 {
        append(&e.lights, &mut e.numlights);
    }
    store(f, light, &e, &lit);

    if f.shadowmapping {
        (*light).shadowmapsidesize = xrs_shadow_sidesize(light, &(*f.view).origin, f.precision, f.minsize, f.maxsize, f.border);
    }
}

/// Moves the second list to the end of the first.
unsafe fn append(lists: &[*mut *mut entity_render_t; 2], counts: &mut [c_int; 2]) {
    core::ptr::copy_nonoverlapping(lists[1], lists[0].add(counts[0] as usize), counts[1] as usize);
    *counts = [counts[0] + counts[1], 0];
}

/// Clears what the last frame left in the light, then the tests that need no list. False: it doesn't show.
unsafe fn reset_and_cull(f: &LightFrame, light: *mut rtlight_t) -> bool {
    let l = &mut *light;
    l.draw = false;
    l.cached_numlightentities = 0;
    l.cached_numlightentities_noselfshadow = 0;
    l.cached_numshadowentities = 0;
    l.cached_numshadowentities_noselfshadow = 0;
    l.cached_numsurfaces = 0;
    l.cached_lightentities = null_mut();
    l.cached_lightentities_noselfshadow = null_mut();
    l.cached_shadowentities = null_mut();
    l.cached_shadowentities_noselfshadow = null_mut();
    l.cached_shadowtrispvs = null_mut();
    l.cached_lighttrispvs = null_mut();
    l.cached_surfacelist = null_mut();
    l.shadowmapsidesize = 0;

    // black, or only a corona
    let nolight = length2(&l.color) * (l.ambientscale + l.diffusescale + l.specularscale) < DARK;
    // compiling and loading come before any test for visibility, to happen when a level starts and not in the game
    if l.isstatic != 0 && !nolight && l.compiled == 0 && f.compile != 0 {
        (f.compilelight)(light);
    }
    let l = &mut *light;
    l.currentcubemap = if l.cubemapname[0] != 0 { (f.getcubemap)(l.cubemapname.as_ptr()) } else { f.whitecube };

    l.currentcolor = scale(&l.color, style_value(f.rtstylevalue, l.style) * f.intensityscale);
    if length2(&l.currentcolor) < DARK || nolight {
        return false;
    }

    if f.cullpvs != 0 && !f.world.is_null() {
        if let Some(touches) = (*f.world).brush.BoxTouchingVisibleLeafs {
            if touches(f.world, f.leafvisible, l.cullmins.as_ptr(), l.cullmaxs.as_ptr()) == 0 {
                return false;
            }
        }
    }
    if f.culltrace != 0 {
        if l.trace_timer != f.realtime {
            let samples = if l.trace_timer == 0.0 { f.see.tempsamples } else { f.see.samples };
            if can_see_box(&f.cansee, samples, &f.see, &(*f.view).origin, &l.cullmins, &l.cullmaxs) {
                l.trace_timer = f.realtime;
            }
        }
        if f.realtime - l.trace_timer > f.see.delay as f64 {
            return false;
        }
    }
    if off_screen(f, &l.cullmins, &l.cullmaxs) {
        return false;
    }

    // GetLightInfo usually makes this smaller
    l.cached_cullmins = l.cullmins;
    l.cached_cullmaxs = l.cullmaxs;
    xrs_shadow_casterplanes(l, f.view, f.trippy);

    // r_shadow_bouncegrid 2 shows only the grid, but a static grid doesn't have the dynamic lights
    if f.bouncegrid == 2 && (l.isstatic != 0 || f.bouncegridstatic == 0) {
        return false;
    }
    true
}

/// R_CullFrustum
unsafe fn off_screen(f: &LightFrame, mins: &Vec3, maxs: &Vec3) -> bool {
    f.trippy == 0 && cull_box(mins, maxs, (*f.view).planes(), FRUSTUM_NEAR)
}

/// The leafs, surfaces and triangles of the world the light reaches. None: what it reaches is off screen.
unsafe fn world_lit(f: &LightFrame, light: *mut rtlight_t) -> Option<WorldLit> {
    let l = &*light;
    if l.compiled != 0 && f.compile != 0 {
        return Some(WorldLit {
            numleafs: l.static_numleafs,
            leaflist: l.static_leaflist,
            leafpvs: l.static_leafpvs,
            numsurfaces: l.static_numsurfaces,
            surfacelist: l.static_surfacelist,
            shadowtrispvs: l.static_shadowtrispvs,
            lighttrispvs: l.static_lighttrispvs,
        });
    }
    let info = if f.world.is_null() { None } else { (*f.world).GetLightInfo };
    let Some(info) = info else {
        return Some(WorldLit { numleafs: 0, leaflist: null(), leafpvs: null(), numsurfaces: 0, surfacelist: null_mut(), shadowtrispvs: null_mut(), lighttrispvs: null_mut() });
    };
    let (radius, planes, noocclusion) = (l.radius, l.cached_numfrustumplanes, l.shadow == 0);
    let (mut numleafs, mut numsurfaces) = (0, 0);
    info(
        f.worldentity,
        (&raw mut (*light).shadoworigin).cast(),
        radius,
        (&raw mut (*light).cached_cullmins).cast(),
        (&raw mut (*light).cached_cullmaxs).cast(),
        f.leaflist,
        f.leafpvs,
        &mut numleafs,
        f.surfacelist,
        f.surfacepvs,
        &mut numsurfaces,
        f.shadowtrispvs,
        f.lighttrispvs,
        f.visitingleafpvs,
        planes,
        (&raw const (*light).cached_frustumplanes).cast(),
        noocclusion,
    );
    xrs_shadow_casterplanes(light, f.view, f.trippy);
    if off_screen(f, &(*light).cached_cullmins, &(*light).cached_cullmaxs) {
        return None;
    }
    Some(WorldLit { numleafs, leaflist: f.leaflist, leafpvs: f.leafpvs, numsurfaces, surfacelist: f.surfacelist, shadowtrispvs: f.shadowtrispvs, lighttrispvs: f.lighttrispvs })
}

/// Keeps the lists in the light: those in shared buffers are copied, a compiled light has its own.
unsafe fn store(f: &LightFrame, light: *mut rtlight_t, e: &LightEntities, lit: &WorldLit) {
    let list = |p: *mut *mut entity_render_t, n: c_int| (f.store)(n as usize * size_of::<*mut entity_render_t>(), p.cast()).cast();
    let l = &mut *light;
    l.cached_numlightentities = e.numlights[0];
    l.cached_numlightentities_noselfshadow = e.numlights[1];
    l.cached_numshadowentities = e.numshadows[0];
    l.cached_numshadowentities_noselfshadow = e.numshadows[1];
    l.cached_numsurfaces = lit.numsurfaces;
    l.cached_lightentities = list(e.lights[0], e.numlights[0]);
    l.cached_lightentities_noselfshadow = list(e.lights[1], e.numlights[1]);
    l.cached_shadowentities = list(e.shadows[0], e.numshadows[0]);
    l.cached_shadowentities_noselfshadow = list(e.shadows[1], e.numshadows[1]);
    if core::ptr::eq(lit.shadowtrispvs, f.shadowtrispvs) {
        let bytes = ((*f.world).surfmesh.num_triangles + 7) >> 3;
        l.cached_shadowtrispvs = (f.store)(bytes as usize, lit.shadowtrispvs.cast()).cast();
        l.cached_lighttrispvs = (f.store)(bytes as usize, lit.lighttrispvs.cast()).cast();
        l.cached_surfacelist = (f.store)(lit.numsurfaces as usize * size_of::<c_int>(), lit.surfacelist.cast()).cast();
    } else {
        l.cached_shadowtrispvs = lit.shadowtrispvs;
        l.cached_lighttrispvs = lit.lighttrispvs;
        l.cached_surfacelist = lit.surfacelist;
    }
}

/// All lights there are, and the list of those in this frame (`xrs_scenelights_t`).
#[repr(C)]
pub struct SceneLights {
    /// r_shadow_worldlightsarray
    pub world: *const memexpandablearray_t,
    /// r_refdef.scene.lights
    pub dynamic: *const *mut rtlight_t,
    /// r_shadow_scenelightlist, r_shadow_scenenumlights, r_shadow_scenemaxlights
    pub list: *mut *mut *mut rtlight_t,
    pub num: *mut c_int,
    pub max: *mut c_int,
    /// the list with room for that many lights
    pub resize: unsafe extern "C" fn(*mut *mut rtlight_t, c_int) -> *mut *mut rtlight_t,
    pub numdynamic: c_int,
    /// LIGHTFLAG_REALTIMEMODE or LIGHTFLAG_NORMALMODE
    pub lightflag: c_int,
    /// r_shadow_debuglight
    pub debuglight: c_int,
    /// gl_flashblend
    pub flashblend: c_int,
    /// r_refdef.scene.rtdlight
    pub rtdlight: bool,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<SceneLights>() == 72);

impl SceneLights {
    /// R_Shadow_PrepareLights_AddSceneLight; full lists drop the light
    unsafe fn add(&self, light: *mut rtlight_t) {
        let n = *self.num;
        if *self.max <= n {
            if n >= MAX_SCENELIGHTS {
                return;
            }
            *self.max = bound(1024, *self.max * 2, MAX_SCENELIGHTS);
            *self.list = (self.resize)(*self.list, *self.max);
        }
        *(*self.list).add(n as usize) = light;
        *self.num = n + 1;
    }
}

/// world lights to look at ahead
const AHEAD: usize = 4;

/// The part of R_Shadow_PrepareLights that goes through the lights: prepares all of them and lists them for drawing.
///
/// # Safety
/// `f` as in `xrs_shadow_preparelight`, `s` valid with everything it points to.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_preparelights(f: *const LightFrame, s: *const SceneLights) {
    let (f, s) = (&*f, &*s);
    *s.num = 0;
    let size = (*s.world).recordsize;
    for (_, light) in records::<dlight_t>(&*s.world) {
        // most lights of a map are often of the other mode: only this is read of them
        prefetch((&raw const (*light).flags).wrapping_byte_add(AHEAD * size));
        if (*light).flags & s.lightflag != 0 {
            let light = &raw mut (*light).rtlight;
            prepare(f, light);
            s.add(light);
        }
    }
    let dynamic = (0..s.numdynamic.max(0) as usize).map(|i| *s.dynamic.add(i));
    if s.rtdlight {
        for light in dynamic {
            prepare(f, light);
            s.add(light);
        }
    } else if s.flashblend != 0 {
        for light in dynamic {
            let l = &mut *light;
            l.currentcolor = scale(&l.color, style_value(f.stylevalue, l.style) * f.intensityscale);
        }
    }

    // one light on its own, after all were prepared as usual
    if s.debuglight >= 0 {
        *s.num = 0;
        if let Some(light) = record::<dlight_t>(&*s.world, s.debuglight as usize) {
            let light = &raw mut (*light).rtlight;
            prepare(f, light);
            s.add(light);
        }
    }
}
