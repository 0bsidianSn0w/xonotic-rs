// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rsurf.c and engine/svbsp.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The engine variables and functions used here. engine/xrs_surf.h has the same record and checks the numbers.

use crate::material::env::RSurface;
use crate::sys::{entity_render_t, mempool_t, model_t, mplane_t, msurface_t, r_meshbuffer_t, texture_t};
use core::ffi::{c_char, c_int, c_uchar, c_uint, c_void};

/// `svbsp_node_t`
#[repr(C)]
pub struct SvbspNode {
    pub parent: c_int,
    pub children: [c_int; 2],
    pub padding: c_int,
    pub plane: [f32; 4],
}

/// `svbsp_t`: the shadow volumes of a light as one tree (svbsp.c)
#[repr(C)]
pub struct Svbsp {
    pub origin: [f32; 3],
    pub numnodes: c_int,
    pub maxnodes: c_int,
    pub nodes: *mut SvbspNode,
    pub ranoutofnodes: c_int,
    /// occluders rejected, accepted, their fragments rejected, accepted; the same for queries
    pub stats: [c_int; 8],
}

/// `SVBSP_Init`
pub type SvbspInit = unsafe extern "C" fn(*mut Svbsp, *const f32, c_int, *mut SvbspNode);
/// `SVBSP_AddPolygon`, the last three arguments are a callback
pub type SvbspAdd = unsafe extern "C" fn(*mut Svbsp, c_int, *const f32, c_int, *const c_void, *mut c_void, c_int) -> c_int;

/// `Portal_Visibility`
pub type PortalVisibility = unsafe extern "C" fn(
    *mut model_t, *const f32, *mut c_int, *mut c_uchar, *mut c_int, *mut c_int, *mut c_uchar, *mut c_int, *const mplane_t, c_int, c_int, *const f32, *const f32, *mut f32, *mut f32,
    *mut c_uchar, *mut c_uchar, *mut c_uchar,
);

/// `xrs_surf_env_t`
#[repr(C)]
pub struct Env {
    pub rsurface: *mut RSurface,
    /// r_refdef.stats
    pub stats: *mut c_int,
    pub worldmodel: *const *mut model_t,
    pub worldentity: *const *mut entity_render_t,
    // r_refdef.view
    pub view_origin: *const [f32; 3],
    pub view_forward: *const [f32; 3],
    pub frustum: *const mplane_t,
    pub numfrustumplanes: *const c_int,
    pub usecustompvs: *const bool,
    pub usevieworiginculling: *const c_int,
    pub cullface_back: *const c_int,
    // r_refdef.viewcache
    pub leafvisible: *const *mut c_uchar,
    pub surfacevisible: *const *mut c_uchar,
    pub pvsbits: *mut *mut c_uchar,
    pub novis: *mut bool,
    /// host.realtime
    pub realtime: *const f64,
    pub mempool: *const *mut mempool_t,
    /// r_fb.water.renderingscene
    pub renderingwater: *const bool,
    pub usingdeferredprepass: *const bool,
    /// r_shadow_compilingrtlight, null unless a light is compiled
    pub compilingrtlight: *const *mut c_void,
    pub svbsp: *mut Svbsp,
    // cvars (.integer or .value)
    pub r_trippy: *const c_int,
    pub r_novis: *const c_int,
    pub r_lockpvs: *const c_int,
    pub r_lockvisibility: *const c_int,
    pub r_useportalculling: *const c_int,
    pub r_usesurfaceculling: *const c_int,
    pub r_nearclip: *const f32,
    pub r_vis_trace: *const c_int,
    pub r_vis_trace_surfaces: *const c_int,
    pub r_vis_trace_samples: *const c_int,
    pub r_vis_trace_samples_value: *const f32,
    pub r_vis_trace_eyejitter: *const f32,
    pub r_vis_trace_enlarge: *const f32,
    pub r_vis_trace_expand: *const f32,
    pub r_vis_trace_pad: *const f32,
    pub r_vis_trace_delay: *const f32,
    pub sortsurfaces: *const c_int,
    pub frontsidecasting: *const c_int,
    pub compileportalculling: *const c_int,
    pub dlight_portalculling: *const c_int,
    pub compilesvbsp: *const c_int,
    pub dlight_svbspculling: *const c_int,
    pub usebihculling: *const c_int,
    pub developer_extra: *const c_int,
    pub sortsurfacesbynearest: *const c_int,
    // functions
    pub canseebox: unsafe extern "C" fn(c_int, f32, f32, f32, f32, *const f32, *const f32, *const f32) -> bool,
    pub currenttexture: unsafe extern "C" fn(*mut texture_t) -> *mut texture_t,
    pub activate: unsafe extern "C" fn(*const entity_render_t, bool, bool, bool),
    pub addwaterplane: unsafe extern "C" fn(*mut msurface_t, c_int),
    pub framedata_alloc: unsafe extern "C" fn(usize) -> *mut c_void,
    pub framedata_mark: unsafe extern "C" fn(),
    pub framedata_return: unsafe extern "C" fn(),
    pub svbsp_init: SvbspInit,
    pub svbsp_add: SvbspAdd,
    pub portal_visibility: PortalVisibility,
    pub dprintf: unsafe extern "C" fn(*const c_char, ...),
    pub cullface: unsafe extern "C" fn(c_int),
    pub prepare: unsafe extern "C" fn(c_int, c_int, *mut *const msurface_t),
    pub prepare_vertex3f: unsafe extern "C" fn(c_int, *const f32, *const r_meshbuffer_t, c_int),
    pub drawbatch: unsafe extern "C" fn(),
    pub renderlighting: unsafe extern "C" fn(c_int, *mut *const msurface_t),
    /// puts one surface into the transparent queue, to be lit by rsurface.rtlight
    pub addtransparent: unsafe extern "C" fn(c_uint, *const f32, *const entity_render_t, c_int),
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    use crate::sys::{bih_leaf_t, bih_node_t, mnode_t, mportal_t, msurface_lightmapinfo_t};
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Env>() == 63 * 8);
    assert!(size_of::<Svbsp>() == 72 && offset_of!(Svbsp, nodes) == 24 && offset_of!(Svbsp, stats) == 36);
    assert!(size_of::<SvbspNode>() == 32);
    assert!(size_of::<mportal_t>() == 96 && offset_of!(mportal_t, numpoints) == 24 && offset_of!(mportal_t, mins) == 40 && offset_of!(mportal_t, tracetime) == 88);
    assert!(size_of::<bih_node_t>() == 60 && size_of::<bih_leaf_t>() == 40 && offset_of!(bih_leaf_t, itemindex) == 36);
    assert!(size_of::<mnode_t>() == 80 && offset_of!(mnode_t, children) == 56 && offset_of!(msurface_lightmapinfo_t, stainsamples) == 32);
};

/// indices into `r_refdef.stats`
pub mod stat {
    pub const WORLD_LEAFS: usize = 6;
    pub const WORLD_PORTALS: usize = 7;
    pub const LIGHTS_SHADOWTRIANGLES: usize = 22;
    pub const LIGHTS_DYNAMICSHADOWTRIANGLES: usize = 23;
}

/// TRANSPARENTSORT_*
pub mod sort {
    pub const SKY: u32 = 0;
    pub const HUD: u32 = 2;
}

/// `CHECKPVSBIT`
/// # Safety
/// `bits` has bit `i`, if that isn't negative.
#[inline(always)]
pub unsafe fn bit(bits: *const c_uchar, i: c_int) -> bool {
    i >= 0 && *bits.add((i >> 3) as usize) & (1 << (i & 7)) != 0
}

/// `SETPVSBIT`
/// # Safety
/// as [`bit`]
#[inline(always)]
pub unsafe fn set_bit(bits: *mut c_uchar, i: c_int) {
    if i >= 0 {
        *bits.add((i >> 3) as usize) |= 1 << (i & 7);
    }
}

impl Env {
    #[inline(always)]
    pub(super) unsafe fn count(&self, stat: usize, n: c_int) {
        let s = self.stats.add(stat);
        *s = (*s).wrapping_add(n);
    }
}
