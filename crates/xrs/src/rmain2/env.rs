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

//! The engine's variables and functions that the modules for one frame use, and its types that nothing else mirrors.

use super::decals::Queued;
use super::program;
use crate::material::env::{self as material, WaterState};
use crate::matrix::Matrix4x4;
use crate::shadow::{Plane, View, Viewport};
use crate::sys::{bih_t, cvar_t, decalsystem_t, entity_render_t, memexpandablearray_t, model_t, msurface_t, r_meshbuffer_t, rtexture_t, skinframe_s};
use core::ffi::{c_int, c_uchar, c_uint, c_void};
use core::mem::{offset_of, size_of};
use core::ops::{Deref, DerefMut};

/// `r_refdef_view_t`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FullView {
    pub view: View,
    pub colormask: [c_int; 4],
    pub colorscale: f32,
    pub clear: bool,
    pub isoverlay: bool,
    pub ismain: bool,
    pub showdebug: bool,
    pub cullface_front: c_int,
    pub cullface_back: c_int,
    pub quality: f32,
}

impl Deref for FullView {
    type Target = View;
    fn deref(&self) -> &View {
        &self.view
    }
}
impl DerefMut for FullView {
    fn deref_mut(&mut self) -> &mut View {
        &mut self.view
    }
}

/// `r_refdef_viewcache_t`: what the view sees
#[repr(C)]
pub struct ViewCache {
    pub maxentities: c_int,
    pub world_numleafs: c_int,
    pub world_numsurfaces: c_int,
    pub entityvisible: *mut c_uchar,
    pub world_pvsbits: *mut c_uchar,
    pub world_leafvisible: *mut c_uchar,
    pub world_surfacevisible: *mut c_uchar,
    pub world_novis: bool,
}

/// `textype_t`
pub mod textype {
    use core::ffi::c_int;
    pub const UNUSED: c_int = 0;
    pub const COLORBUFFER: c_int = 17;
    pub const COLORBUFFER16F: c_int = 18;
    pub const COLORBUFFER32F: c_int = 19;
    pub const DEPTHBUFFER24STENCIL8: c_int = 22;
}

/// `r_rendertarget_t`: textures that can be drawn to
#[repr(C)]
pub struct Target {
    /// of the corners of the screen, as `r_screenvertex3f`
    pub texcoord2f: [f32; 8],
    pub width: c_int,
    pub height: c_int,
    pub colortextype: [c_int; 4],
    pub depthtextype: c_int,
    pub depthisrenderbuffer: bool,
    pub fbo: c_int,
    pub colortexture: [*mut rtexture_t; 4],
    pub depthtexture: *mut rtexture_t,
    /// `host.realtime` of the frame it was last used in, no other pass may get it in that frame
    pub lastusetime: f64,
}

/// `r_framebufferstate_t`
#[repr(C)]
pub struct Framebuffers {
    /// of the color buffer
    pub textype: c_int,
    pub width: c_int,
    pub height: c_int,
    pub screen: *mut Target,
    pub bloom: *mut Target,
    /// the last frame, for motion blur
    pub ghost: *mut rtexture_t,
    pub ghosttexcoord2f: [f32; 8],
    pub bloomwidth: c_int,
    pub bloomheight: c_int,
    pub offsettexcoord2f: [f32; 8],
    pub water: WaterState,
    pub ghost_valid: bool,
    pub usedepthtextures: bool,
    pub rendertargets: memexpandablearray_t,
}

/// what motion blur remembers between frames (xrs_blur_t)
#[repr(C)]
pub struct Blur {
    pub average: f32,
    pub oldangles: [f32; 3],
}

/// xrs_frame_env_t. Cvars are whole, most are only looked at once per frame.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Env {
    // the rest of the renderer's state
    pub material: *const material::Env,
    pub program: *const program::Env,
    pub view: *mut FullView,
    pub viewcache: *mut ViewCache,
    pub fb: *mut Framebuffers,
    pub viewblend: *const [f32; 4],
    pub nearclip: *const f64,
    pub farclip: *const f64,
    pub lightmapintensity: *const f32,
    pub ambientintensity: *const f32,
    pub lightstylevalue: *const u16,
    pub envmap: *const bool,
    pub lastdrawscreentime: *const f64,
    pub viewscalefps: *mut f32,
    pub blur: *mut Blur,
    // entities
    pub entities: *const *mut *mut entity_render_t,
    pub numentities: *const c_int,
    pub surfacelist: *mut *mut *const msurface_t,
    pub maxsurfacelist: *mut c_int,
    // decals
    pub scenetime: *const f64,
    pub decalsequence: *const c_uint,
    pub decalqueue: *const Queued,
    pub numqueueddecals: *mut c_int,
    pub decalskinframe: *const *mut skinframe_s,
    // the client and the screen
    pub realtime: *const f64,
    pub time: *const f64,
    pub oldtime: *const f64,
    pub realframetime: *const f64,
    pub motionbluralpha: *mut f32,
    pub movement_velocity: *const [f32; 3],
    pub viewangles: *const [f32; 3],
    pub damage: *const f32,
    pub renderpath: *const c_int,
    pub modeheight: *const c_int,
    pub samples: *const c_int,
    pub maxtexturesize: *const c_uint,
    pub stencil: *const bool,
    pub screenvertex3f: *const f32,
    pub quad3i: *const c_int,
    pub quad3s: *const u16,
    // cvars
    pub r_hdr_irisadaptation: *mut cvar_t,
    pub r_hdr_irisadaptation_multiplier: *mut cvar_t,
    pub r_hdr_irisadaptation_minvalue: *mut cvar_t,
    pub r_hdr_irisadaptation_maxvalue: *mut cvar_t,
    pub r_hdr_irisadaptation_value: *mut cvar_t,
    pub r_hdr_irisadaptation_fade_up: *mut cvar_t,
    pub r_hdr_irisadaptation_fade_down: *mut cvar_t,
    pub r_hdr_irisadaptation_radius: *mut cvar_t,
    pub r_useinfinitefarclip: *mut cvar_t,
    pub r_showsurfaces: *mut cvar_t,
    pub r_speeds: *mut cvar_t,
    pub r_lockvisibility: *mut cvar_t,
    pub r_lockpvs: *mut cvar_t,
    pub r_q1bsp_lightmap_updates_enabled: *mut cvar_t,
    pub r_q1bsp_lightmap_updates_hidden_surfaces: *mut cvar_t,
    pub r_q1bsp_lightmap_updates_combine: *mut cvar_t,
    pub r_usedepthtextures: *mut cvar_t,
    pub r_viewfbo: *mut cvar_t,
    pub r_viewscale: *mut cvar_t,
    pub r_viewscale_fpsscaling: *mut cvar_t,
    pub r_viewscale_fpsscaling_target: *mut cvar_t,
    pub r_viewscale_fpsscaling_multiply: *mut cvar_t,
    pub r_viewscale_fpsscaling_stepmax: *mut cvar_t,
    pub r_viewscale_fpsscaling_stepsize: *mut cvar_t,
    pub r_viewscale_fpsscaling_min: *mut cvar_t,
    pub r_bloom: *mut cvar_t,
    pub r_bloom_resolution: *mut cvar_t,
    pub r_bloom_blur: *mut cvar_t,
    pub r_bloom_colorscale: *mut cvar_t,
    pub r_bloom_colorexponent: *mut cvar_t,
    pub r_bloom_brighten: *mut cvar_t,
    pub r_bloom_colorsubtract: *mut cvar_t,
    pub r_motionblur: *mut cvar_t,
    pub r_damageblur: *mut cvar_t,
    pub r_motionblur_velocityfactor: *mut cvar_t,
    pub r_motionblur_velocityfactor_minspeed: *mut cvar_t,
    pub r_motionblur_velocityfactor_maxspeed: *mut cvar_t,
    pub r_motionblur_mousefactor: *mut cvar_t,
    pub r_motionblur_mousefactor_minspeed: *mut cvar_t,
    pub r_motionblur_mousefactor_maxspeed: *mut cvar_t,
    pub r_motionblur_averaging: *mut cvar_t,
    pub r_motionblur_minblur: *mut cvar_t,
    pub r_motionblur_maxblur: *mut cvar_t,
    pub r_motionblur_randomize: *mut cvar_t,
    pub r_glsl_postprocess: *mut cvar_t,
    pub r_glsl_saturation: *mut cvar_t,
    pub r_fxaa: *mut cvar_t,
    pub r_colorfringe: *mut cvar_t,
    pub r_rendertarget_debug: *mut cvar_t,
    pub r_water: *mut cvar_t,
    pub r_water_clippingplanebias: *mut cvar_t,
    pub r_water_resolutionmultiplier: *mut cvar_t,
    pub r_water_lowquality: *mut cvar_t,
    pub r_water_cameraentitiesonly: *mut cvar_t,
    pub r_water_scissormode: *mut cvar_t,
    pub r_water_hideplayer: *mut cvar_t,
    pub chase_active: *mut cvar_t,
    pub cl_decals_models: *mut cvar_t,
    pub cl_decals_bias: *mut cvar_t,
    pub cl_decals_newsystem_intensitymultiplier: *mut cvar_t,
    pub cl_decals_max: *mut cvar_t,
    pub cl_decals_time: *mut cvar_t,
    pub cl_decals_fadetime: *mut cvar_t,
    pub r_polygonoffset_decals_factor: *mut cvar_t,
    pub r_polygonoffset_decals_offset: *mut cvar_t,
    pub r_shadows: *mut cvar_t,
    pub r_shadow_realtime_world: *mut cvar_t,
    pub r_shadow_realtime_dlight: *mut cvar_t,
    pub r_dynamic: *mut cvar_t,
    pub r_drawparticles: *mut cvar_t,
    pub r_drawdecals: *mut cvar_t,
    // memory
    pub alloc: unsafe extern "C" fn(usize) -> *mut c_void,
    pub modelalloc: unsafe extern "C" fn(*mut model_t, usize) -> *mut c_void,
    pub free: unsafe extern "C" fn(*mut c_void),
    pub setcvar: unsafe extern "C" fn(*mut cvar_t, f32),
    pub allocrecord: unsafe extern "C" fn(*mut memexpandablearray_t) -> *mut c_void,
    pub freerecord: unsafe extern "C" fn(*mut memexpandablearray_t, *mut c_void),
    pub indexrange: unsafe extern "C" fn(*const memexpandablearray_t) -> usize,
    // entities and surfaces
    pub animcache: unsafe extern "C" fn(*mut entity_render_t, bool, bool) -> bool,
    pub drawnomodel: unsafe extern "C" fn(*mut entity_render_t),
    pub lightpoint: unsafe extern "C" fn(*mut f32, *mut f32, *mut f32, *const f32, c_int, f32, f32),
    pub activate: unsafe extern "C" fn(*const entity_render_t, bool, bool, bool),
    pub drawdebugmodel: unsafe extern "C" fn(),
    pub buildlightmap: unsafe extern "C" fn(*const entity_render_t, *mut msurface_t, c_int),
    pub queuesurfaces: unsafe extern "C" fn(*mut entity_render_t, c_int, *mut *const msurface_t, c_int, bool, bool, bool, bool),
    // decals
    pub resetdecals: unsafe extern "C" fn(*mut decalsystem_t),
    pub expanddecals: unsafe extern "C" fn(*mut decalsystem_t),
    pub trianglesforbox: unsafe extern "C" fn(*const bih_t, c_int, *mut c_int, *mut c_int, *const f32, *const f32) -> c_int,
    pub decalentity: unsafe extern "C" fn(*mut entity_render_t, c_int, c_int),
    // views and render targets
    pub ortho: unsafe extern "C" fn(*mut Viewport, *const Matrix4x4, c_int, c_int, c_int, c_int, f32, f32, f32, f32, f32, f32, *const f32),
    pub ortho3d: unsafe extern "C" fn(*mut Viewport, *const Matrix4x4, c_int, c_int, c_int, c_int, f32, f32, f32, f32, *const f32),
    pub perspective: unsafe extern "C" fn(*mut Viewport, *const Matrix4x4, c_int, c_int, c_int, c_int, f32, f32, f32, f32, *const f32),
    pub infinite: unsafe extern "C" fn(*mut Viewport, *const Matrix4x4, c_int, c_int, c_int, c_int, f32, f32, f32, *const f32),
    pub setviewport: unsafe extern "C" fn(*const Viewport),
    pub settargets: unsafe extern "C" fn(c_int),
    pub maketextures: unsafe extern "C" fn(*mut Target, c_uint),
    pub makeghost: unsafe extern "C" fn(c_int, c_int, c_int) -> *mut rtexture_t,
    pub freetexture: unsafe extern "C" fn(*mut rtexture_t),
    pub destroyfbo: unsafe extern "C" fn(c_int),
    pub copytotexture: unsafe extern "C" fn(*mut rtexture_t, c_int, c_int, c_int, c_int, c_int, c_int),
    pub reset2d: unsafe extern "C" fn(c_int, *mut rtexture_t, *mut rtexture_t, c_int, c_int, c_int, c_int),
    pub reset3d: unsafe extern "C" fn(c_int, *mut rtexture_t, *mut rtexture_t, c_int, c_int, c_int, c_int),
    pub updateview: unsafe extern "C" fn(*const c_int),
    pub renderscene: unsafe extern "C" fn(c_int, *mut rtexture_t, *mut rtexture_t, c_int, c_int, c_int, c_int),
    pub transformview: unsafe extern "C" fn(c_int, *mut Matrix4x4, *mut Plane, *mut f32) -> bool,
    pub fatpvs: unsafe extern "C" fn(*const f32, *mut *mut c_uchar, bool),
    pub scissorforbox: unsafe extern "C" fn(*const f32, *const f32, *mut c_int) -> bool,
    pub watererror: unsafe extern "C" fn(),
    pub uservecs: unsafe extern "C" fn(*mut [f32; 4]),
    pub stereo: unsafe extern "C" fn() -> bool,
    pub stereomasking: unsafe extern "C" fn() -> bool,
    // drawing
    pub entitymatrix: unsafe extern "C" fn(*const Matrix4x4),
    pub clearscreen: unsafe extern "C" fn(bool),
    pub scissor: unsafe extern "C" fn(c_int, c_int, c_int, c_int),
    pub scissortest: unsafe extern "C" fn(c_int),
    pub clear: unsafe extern "C" fn(c_int, *const f32, f32, c_int),
    pub color: unsafe extern "C" fn(f32, f32, f32, f32),
    pub arrays_generic: unsafe extern "C" fn(c_int, *const f32, *const f32, *const f32),
    pub arrays_mesh: unsafe extern "C" fn(c_int, *const f32, *const f32, *const f32, *const f32, *const f32, *const f32, *const f32),
    pub drawelements: unsafe extern "C" fn(c_int, c_int, c_int, c_int, *const c_int, *const r_meshbuffer_t, c_int, *const u16, *const r_meshbuffer_t, c_int),
}

const _: () = {
    assert!(size_of::<FullView>() == 724 && offset_of!(FullView, colormask) == 688 && offset_of!(FullView, clear) == 708);
    assert!(offset_of!(FullView, cullface_front) == 712);
};
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<Env>() == 160 * 8);
    assert!(size_of::<ViewCache>() == 56 && offset_of!(ViewCache, entityvisible) == 16);
    assert!(size_of::<Target>() == 120 && offset_of!(Target, colortexture) == 72 && offset_of!(Target, lastusetime) == 112);
    assert!(offset_of!(Framebuffers, screen) == 16 && offset_of!(Framebuffers, ghosttexcoord2f) == 40);
    assert!(offset_of!(Framebuffers, water) == 112 && offset_of!(Framebuffers, ghost_valid) == 1704);
    assert!(offset_of!(Framebuffers, rendertargets) == 1712);
};

/// `cvar.integer`
#[inline(always)]
pub(super) unsafe fn int(cvar: *const cvar_t) -> c_int {
    (*cvar).integer
}

/// `cvar.value`
#[inline(always)]
pub(super) unsafe fn value(cvar: *const cvar_t) -> f32 {
    (*cvar).value
}

/// C's `bound`: lo if v is NaN
#[inline(always)]
pub(super) fn bound<T: PartialOrd>(lo: T, v: T, hi: T) -> T {
    if v >= lo {
        if v < hi { v } else { hi }
    } else {
        lo
    }
}

/// adds to a statistic
#[inline(always)]
pub(super) unsafe fn count(env: &Env, stat: usize, n: c_int) {
    let stat = (*env.material).stats.add(stat);
    *stat = (*stat).wrapping_add(n);
}

/// indices into `r_refdef.stats`
pub mod stat {
    pub const ENTITIES: usize = 3;
    pub const ENTITIES_SURFACES: usize = 4;
    pub const ENTITIES_TRIANGLES: usize = 5;
    pub const DRAWNDECALS: usize = 13;
    pub const BLOOM: usize = 33;
    pub const BLOOM_COPYPIXELS: usize = 34;
    pub const BLOOM_DRAWPIXELS: usize = 35;
    pub const RENDERTARGETS_USED: usize = 36;
    pub const RENDERTARGETS_PIXELS: usize = 37;
}

/// `GL_FRONT` and `GL_BACK`
pub const GL_FRONT: c_int = 0x404;
pub const GL_BACK: c_int = 0x405;
