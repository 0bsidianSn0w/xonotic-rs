// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_particles.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What spawning needs from the engine: xrs_particleenv_t of cl_particles.c, a constant table of addresses (so a call
//! costs nothing to set up) and functions to call back.

use super::ParticleTexture;
use crate::sys::{cvar_t, particle_t, trace_t};
use core::ffi::{c_char, c_int};

/// MAX_PARTICLETEXTURES
pub const TEXTURES: usize = 256;

/// A light, xrs_particlelight_t. `cubemapnum` 0 or less is none, `nearest` takes the unfiltered one.
#[repr(C)]
pub struct Light {
    pub org: [f32; 3],
    pub radius: f32,
    pub color: [f32; 3],
    pub decay: f32,
    pub lifetime: f32,
    pub corona: f32,
    pub coronasize: f32,
    pub ambient: f32,
    pub diffuse: f32,
    pub specular: f32,
    pub cubemapnum: c_int,
    pub nearest: bool,
    pub shadow: bool,
}

pub type Printf = unsafe extern "C" fn(*const c_char, ...);

/// xrs_particleenv_t
#[repr(C)]
pub struct Env {
    // of cl and the renderer
    pub particles: *const *mut particle_t,
    pub num_particles: *mut c_int,
    pub free_particle: *mut c_int,
    pub max_particles: *const c_int,
    pub time: *const f64,
    pub oldtime: *const f64,
    pub gravity: *const f32,
    pub srgb: *const bool,
    /// gamemode_t
    pub gamemode: *const c_int,
    /// TEXTURES of them
    pub textures: *const ParticleTexture,
    /// 256 colors
    pub palette: *const c_int,
    /// m_bytenormals, 162 of them
    pub normals: *const [f32; 3],
    /// particleeffectname, MAX_PARTICLEEFFECTNAME of them
    pub names: *mut [c_char; 64],
    // cvars
    pub particles_on: *const cvar_t,
    pub quality: *const cvar_t,
    pub quake: *const cvar_t,
    pub blood: *const cvar_t,
    pub blood_alpha: *const cvar_t,
    pub bloodhack: *const cvar_t,
    pub bulletimpacts: *const cvar_t,
    pub explosions_sparks: *const cvar_t,
    pub explosions_shell: *const cvar_t,
    pub rain: *const cvar_t,
    pub snow: *const cvar_t,
    pub smoke: *const cvar_t,
    pub smoke_alpha: *const cvar_t,
    pub smoke_alphafade: *const cvar_t,
    pub sparks: *const cvar_t,
    pub bubbles: *const cvar_t,
    pub forcetraileffects: *const cvar_t,
    pub decals: *const cvar_t,
    pub immediatebloodstain: *const cvar_t,
    // functions
    pub printf: Printf,
    pub dprintf: Printf,
    /// CL_PointSuperContents
    pub pointcontents: unsafe extern "C" fn(*const f32) -> c_int,
    /// CL_TraceLine without monsters: start, end, contents to hit, hitsurfaces, the trace, the entity hit or null
    pub traceline: unsafe extern "C" fn(*const f32, *const f32, c_int, bool, *mut trace_t, *mut c_int),
    /// whether that entity of cl.entities takes decals
    pub allowdecals: unsafe extern "C" fn(c_int) -> bool,
    /// R_DecalSystem_SplatEntities: org, normal, r g b a, s1 t1 s2 t2, size
    #[allow(clippy::type_complexity)]
    pub splat: unsafe extern "C" fn(*const f32, *const f32, f32, f32, f32, f32, f32, f32, f32, f32, f32),
    #[allow(clippy::type_complexity)]
    pub stain: unsafe extern "C" fn(*const f32, f32, c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int),
    /// CL_AllocLightFlash: a light that fades on its own
    pub lightflash: unsafe extern "C" fn(*const Light),
    /// a light of this frame's scene, if there is room (decay and lifetime are not used)
    pub lightscene: unsafe extern "C" fn(*const Light),
    /// R_NewExplosion
    pub explosion: unsafe extern "C" fn(*const f32),
}

/// cvar.integer != 0
#[inline(always)]
pub unsafe fn on(c: *const cvar_t) -> bool {
    (*c).integer != 0
}

/// cvar.value
#[inline(always)]
pub unsafe fn value(c: *const cvar_t) -> f32 {
    (*c).value
}

impl Env {
    /// particlepalette[i]. The C reads outside the table for colors above 255 from QuakeC or a server; here they wrap.
    #[inline(always)]
    pub unsafe fn color(&self, i: c_int) -> c_int {
        *self.palette.add(i as u8 as usize)
    }

    /// s1 t1 s2 t2 of a texture. The C reads outside the table for numbers it doesn't have; here they wrap, as they
    /// do in the byte a particle keeps.
    #[inline(always)]
    pub unsafe fn texcoords(&self, texnum: c_int) -> [f32; 4] {
        const { assert!(TEXTURES == 256) };
        (*self.textures.add(texnum as u8 as usize)).st
    }

    #[inline(always)]
    pub unsafe fn now(&self) -> f64 {
        *self.time
    }
}
