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

//! Particles (replaces the simulation loop of R_DrawParticles and the vertex loop of
//! R_DrawParticle_TransparentCallback in engine/cl_particles.c, run every frame for every particle):
//! - `sim`: moves, fades, collides and kills particles, and queues the visible ones for drawing
//! - `verts`: positions, colors and texture coordinates of the four corners of each queued particle
//! - `v4`: the four-float vector both use (SSE2, or plain arrays on other targets)
//!
//! Spawning, traces, stains, decals, the mesh queue and the draw calls stay in C. The C side fills one of the two
//! records below with everything that is constant for the whole loop (view, cvars) and the functions to call back,
//! so the loops touch nothing but the particles.
//!
//! Exact: the same float math in the same order, the same rand() calls, the same callbacks in the same order.

use crate::sys::{model_t, particle_t, trace_t};
use core::ffi::{c_int, c_void};

mod sim;
pub(crate) use crate::v4;
pub(crate) mod verts;
pub use sim::xrs_particle_sim;
pub use verts::xrs_particle_verts;

/// particletexture_t of cl_particles.c: a rectangle of the particle font (cl_particles.c checks the layout)
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ParticleTexture {
    pub texture: *mut c_void,
    /// s1, t1, s2, t2
    pub st: [f32; 4],
}

/// particletype_t of cl_particles.h
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ParticleType {
    pub blendmode: c_int,
    pub orientation: c_int,
    pub lighting: bool,
}

/// xrs_particleverts_t of cl_particles.c
#[repr(C)]
pub struct ParticleVerts {
    pub particles: *const particle_t,
    /// `num` indices into `particles`
    pub list: *const c_int,
    /// MAX_PARTICLETEXTURES (256) of them, so every texnum is valid
    pub textures: *const ParticleTexture,
    /// PT_TOTAL of them
    pub types: *const ParticleType,
    pub vertex3f: *mut f32,
    pub texcoord2f: *mut f32,
    pub color4f: *mut f32,
    /// None without fog
    pub fog: Option<unsafe extern "C" fn(*const f32) -> f32>,
    pub light: unsafe extern "C" fn(*const f32, *mut f32, *mut f32),
    /// None unless r_showparticleedges
    pub edge: Option<unsafe extern "C" fn(*mut f32, *mut f32)>,
    pub num: c_int,
    pub vieworigin: [f32; 3],
    pub forward: [f32; 3],
    pub left: [f32; 3],
    pub up: [f32; 3],
    pub fogcolor: [f32; 3],
    pub colormultiplier: [f32; 4],
    pub spintime: f32,
    pub size: f32,
    pub fadestart: f32,
    pub fadeend: f32,
}

/// xrs_particlesim_t of cl_particles.c
#[repr(C)]
pub struct ParticleSim {
    pub particles: *mut particle_t,
    pub num_particles: *mut c_int,
    pub free_particle: *mut c_int,
    pub time: f64,
    /// 256 colors
    pub palette: *const c_int,
    /// 8 palette indices each
    pub ramp1: *const c_int,
    pub ramp2: *const c_int,
    pub tex_blooddecal: *const c_int,
    /// null unless particles are culled by the PVS; then its PointInLeaf is set
    pub worldmodel: *mut model_t,
    pub pvsbits: *const u8,
    pub pointcontents: unsafe extern "C" fn(*const f32) -> c_int,
    pub traceline: unsafe extern "C" fn(*const f32, *const f32, c_int, *mut trace_t, *mut c_int),
    #[allow(clippy::type_complexity)]
    pub stain: unsafe extern "C" fn(*const f32, f32, c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int),
    pub decal: unsafe extern "C" fn(c_int, *const f32, *const f32, c_int, c_int, c_int, f32, f32),
    /// queues the listed particles for drawing, in order
    pub queue: unsafe extern "C" fn(*const particle_t, *const c_int, c_int),
    pub frametime: f32,
    pub gravity: f32,
    pub nearclip: f32,
    pub drawdist2: f32,
    pub vieworigin: [f32; 3],
    pub forward: [f32; 3],
    pub blood_scalemin: f32,
    pub blood_scalemax: f32,
    pub blood_alpha: f32,
    pub update: bool,
    pub draw: bool,
    pub collisions: bool,
    pub decals: bool,
    pub bloodsmears: bool,
    pub useperspective: bool,
}

const _: () = assert!(core::mem::size_of::<ParticleType>() == 12);
#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<ParticleTexture>() == 24 && offset_of!(ParticleTexture, st) == 8);
    assert!(size_of::<ParticleVerts>() == 176 && offset_of!(ParticleVerts, num) == 80);
    assert!(offset_of!(ParticleVerts, colormultiplier) == 144 && offset_of!(ParticleVerts, fadeend) == 172);
    assert!(size_of::<ParticleSim>() == 184 && offset_of!(ParticleSim, time) == 24 && offset_of!(ParticleSim, frametime) == 120);
    assert!(offset_of!(ParticleSim, blood_scalemin) == 160 && offset_of!(ParticleSim, update) == 172);
};

// ptype_t of cl_particles.h, the types with behavior of their own
const PT_BEAM: u8 = 4;
const PT_RAIN: u8 = 5;
const PT_SNOW: u8 = 7;
const PT_BUBBLE: u8 = 8;
const PT_BLOOD: u8 = 9;
const PT_ENTITYPARTICLE: u8 = 12;
const PT_EXPLODE: u8 = 13;
const PT_EXPLODE2: u8 = 14;
const PT_TOTAL: u8 = 15;

// porientation_t
const PARTICLE_BILLBOARD: u8 = 0;
const PARTICLE_SPARK: u8 = 1;
const PARTICLE_ORIENTED_DOUBLESIDED: u8 = 2;
const PARTICLE_VBEAM: u8 = 3;
const PARTICLE_HBEAM: u8 = 4;

// pblend_t
const PBLEND_ALPHA: u8 = 0;
const PBLEND_ADD: u8 = 1;
const PBLEND_INVMOD: u8 = 2;
