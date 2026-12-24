// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_main.c and view.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What the client does to its world each frame, between reading the network and rendering.
//!
//! - `state`: the client's state at the start of a level, blank entities, arrays that moved
//! - `network`: the passes over the server's entities: update, trails, and linking into the scene
//! - `relink`: everything else that goes into the scene: the world, static entities, beams, effects, nails
//! - `lights`: light flashes and light styles
//! - `shading`: the light on each entity of the scene
//! - `view`: where the player looks from, and pitch drifting; `gun`: the bobbing and leaning of the view and gun
//! - `flash`: color shifts, from damage to the tint under water
//!
//! Exact: the same floats, the same calls of rand(), the same order of entities and lights in the scene. The
//! engine keeps the globals and passes pointers to them; engine/xrs_clmain.h is the interface. Interpolating a
//! networked entity is in `clents`.

mod flash;
mod gun;
mod lights;
mod network;
mod relink;
mod shading;
mod state;
pub(crate) mod view;

pub use flash::{xrs_v_blend, xrs_v_damage, xrs_v_fade_flashes, Blend};
pub use lights::{xrs_cl_alloc_lightflash, xrs_cl_decay_lightflashes};
pub use network::{xrs_cl_update_collision_entities, xrs_cl_update_entities, xrs_cl_update_view_entities};
pub use relink::{xrs_cl_beam_positions, xrs_cl_effect, xrs_cl_new_tempentity, xrs_cl_relink};
pub use shading::{xrs_cl_shading, Shading};
pub use state::{xrs_cl_default_states, xrs_cl_moved_csqc, xrs_cl_reset};
pub use view::{xrs_v_calcrefdef, xrs_v_drift_pitch, View, ViewCvars};

use crate::clents::RenderSetup;
use crate::matrix::Matrix4x4;
use crate::sys::{beam_t, client_state_t, decalsystem_t, entity_render_t, entity_t, matrix4x4_t, model_t, rtlight_t};
use core::ffi::{c_char, c_int};
use core::mem::{offset_of, size_of};

// the engine's side of xrs_clmain.h
extern "C" {
    /// CL_EntityParticles, R_DecalSystem_Reset, CL_Beam_AddPolygons
    fn xrs_clmain_entityparticles(e: *const entity_t);
    fn xrs_clmain_resetdecals(d: *mut decalsystem_t);
    fn xrs_clmain_beampolygons(b: *const beam_t);
    /// CL_FindNonSolidLocation with a radius of 6, in place
    fn xrs_clmain_nonsolid(origin: *mut f32);
    /// where a line hits the world or sky
    fn xrs_clmain_muzzletrace(start: *const f32, end: *const f32, endpos: *mut [f64; 3]);
}

pub(crate) const MAX_DLIGHTS: usize = 256;
pub(crate) const MAX_LIGHTSTYLES: usize = 256;

const LIGHTFLAG_BOTH: c_int = 1 | 2; // LIGHTFLAG_NORMALMODE, LIGHTFLAG_REALTIMEMODE

/// `r_refdef_scene_t`
#[repr(C)]
pub struct Scene {
    pub time: f64,
    pub worldentity: *mut entity_render_t,
    pub worldmodel: *mut model_t,
    pub entities: *mut *mut entity_render_t,
    pub numentities: c_int,
    pub maxentities: c_int,
    pub tempentities: *mut entity_render_t,
    pub numtempentities: c_int,
    pub maxtempentities: c_int,
    pub expandtempentities: bool,
    pub lights: [*mut rtlight_t; MAX_DLIGHTS],
    pub templights: [rtlight_t; MAX_DLIGHTS],
    pub numlights: c_int,
    pub rtlightstylevalue: [f32; MAX_LIGHTSTYLES],
    pub lightstylevalue: [u16; MAX_LIGHTSTYLES],
    pub ambientintensity: f32,
    pub lightmapintensity: f32,
    pub rtworld: bool,
    pub rtworldshadows: bool,
    pub rtdlight: bool,
    pub rtdlightshadows: bool,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Scene>() == 187984 && offset_of!(Scene, templights) == 2112 && offset_of!(Scene, numlights) == 186432 && offset_of!(Scene, ambientintensity) == 187972);

/// R_RTLight_Update: light, isstatic, matrix (of the light, with the radius as its scale), color, style, cube map or null, shadow,
/// corona, sizes and brightness (`Scales`), flags. It only reads the matrix and color.
type RtLight = unsafe extern "C" fn(*mut rtlight_t, c_int, *const matrix4x4_t, *const f32, c_int, *const c_char, c_int, f32, f32, f32, f32, f32, c_int);
/// corona size, ambient, diffuse, specular
type Scales = [f32; 4];
/// CL_ParticleTrail: effect, count, origins and velocities (smallest and largest), entity, color, whether to make the light and
/// the particles, tints (or null), fade
type ParticleTrail = unsafe extern "C" fn(c_int, f32, *const f32, *const f32, *const f32, *const f32, *mut entity_t, c_int, bool, bool, *const f32, *const f32, f32);

/// `xrs_clframe_t`: what a frame reads besides cl
#[repr(C)]
pub struct Frame {
    pub ent: RenderSetup,
    pub scene: *mut Scene,
    /// r_refdef.view.matrix
    pub view: *const Matrix4x4,
    pub palette_rgb: *const [u8; 3],
    /// the entity of the mesh that engine effects and CSQC polygons draw into
    pub scenemesh: *mut entity_render_t,
    pub rtlight: RtLight,
    pub particletrail: ParticleTrail,
    /// `XRS_CLFRAME_*`
    pub flags: c_int,
}
const _: () = assert!(size_of::<Frame>() == size_of::<RenderSetup>() + 56 || cfg!(not(target_pointer_width = "64")));

const FRAME_NEXUIZ: c_int = 1;
const FRAME_BEAM_POSITIONHACK: c_int = 2;
const FRAME_BEAM_AIMHACK: c_int = 4;
const FRAME_BEAM_LIGHTATEND: c_int = 8;
const FRAME_BEAM_POLYGONS: c_int = 16;
const FRAME_DYNAMICLIGHTS: c_int = 32;
const FRAME_LERPSTYLES: c_int = 64;
const FRAME_DRAWEFFECTS: c_int = 128;

impl Frame {
    #[inline(always)]
    fn has(&self, flag: c_int) -> bool {
        self.flags & flag != 0
    }
}

impl Frame {
    /// Adds a light of this frame only.
    ///
    /// # Safety
    /// the frame is filled in from the client, and there is room for a light
    unsafe fn add_light(&self, matrix: &Matrix4x4, color: &[f32; 3], style: c_int, cubemap: *const c_char, shadow: bool, corona: f32, scales: &Scales) {
        let scene = self.scene;
        let n = (*scene).numlights as usize;
        let light = core::ptr::addr_of_mut!((*scene).templights[n]);
        let [size, ambient, diffuse, specular] = *scales;
        (self.rtlight)(light, 0, c_matrix(matrix), color.as_ptr(), style, cubemap, shadow as c_int, corona, size, ambient, diffuse, specular, LIGHTFLAG_BOTH);
        (*scene).lights[n] = light;
        (*scene).numlights += 1;
    }

    /// CL_ParticleTrail with one origin and velocity and no tint
    ///
    /// # Safety
    /// as above; the pointers have 3 floats
    #[inline(always)]
    unsafe fn trail(&self, effect: c_int, count: f32, from: *const f32, to: *const f32, velocity: *const f32, ent: *mut entity_t, color: c_int, light: bool, particles: bool) {
        let null = core::ptr::null();
        (self.particletrail)(effect, count, from, to, velocity, velocity, ent, color, light, particles, null, null, 1.0);
    }
}

impl Scene {
    /// Whether there is room for another light.
    ///
    /// # Safety
    /// `scene` is the engine's.
    #[inline(always)]
    unsafe fn room_for_light(scene: *const Scene) -> bool {
        ((*scene).numlights as usize) < MAX_DLIGHTS
    }
}

#[inline(always)]
fn c_matrix(m: &Matrix4x4) -> *const matrix4x4_t {
    m as *const Matrix4x4 as *const matrix4x4_t
}

/// the engine's struct as the Rust one, which has the same layout
#[inline(always)]
fn matrix(m: &matrix4x4_t) -> &Matrix4x4 {
    // SAFETY: both are [[f32; 4]; 4]
    unsafe { &*(m as *const matrix4x4_t as *const Matrix4x4) }
}

/// cl.time - cl.oldtime, at most a tenth of a second
///
/// # Safety
/// `cl` is the client's state.
#[inline(always)]
unsafe fn frametime(cl: *const client_state_t) -> f64 {
    crate::clents::boundd(0.0, (*cl).time - (*cl).oldtime, 0.1)
}

/// CL_GetModelByIndex: a model of the server, or with a negative index one of CSQC
///
/// # Safety
/// `cl` is the client's state.
#[inline]
unsafe fn model_by_index(cl: *const client_state_t, index: c_int) -> *mut model_t {
    let list = if index < 0 { core::ptr::addr_of!((*cl).csqc_model_precache) } else { core::ptr::addr_of!((*cl).model_precache) };
    let i = if index < 0 { !index } else { index } as usize;
    if index != 0 && i < (*list).len() {
        (*list)[i]
    } else {
        core::ptr::null_mut()
    }
}

/// VectorNormalize
#[inline(always)]
fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    let l = if l != 0.0 { (1.0 / (l as f64).sqrt()) as f32 } else { l };
    v.map(|x| x * l)
}
