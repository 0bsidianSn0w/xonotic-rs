// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c and engine/r_shadow.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The bounce grid: lights shoot photons that bounce through the world, and a 3D texture collects the light along
//! their paths (r_shadow_bouncegrid).
//!
//! - `spacing`: the size and place of the grid
//! - `assign`: which light shoots how many photons in which directions
//! - `trace`: the path of one photon
//! - `slices`: adds the light of all paths to the grid, one z slice at a time
//! - `pixels`: blur and conversion to texture formats
//!
//! `trace` and `slices` run on several threads (engine/taskqueue.c) at once: a photon is written only by its own
//! task, a slice of the grid only by its own, and everything they share is only read while they run. The settings and
//! photon lists are reached through raw pointers for that reason, never as `&mut State`.

use super::*;

mod assign;
mod pixels;
mod slices;
mod spacing;
mod trace;

pub use assign::*;
pub use pixels::*;
pub use slices::*;
pub use spacing::*;
pub use trace::*;

/// `r_shadow_bouncegrid_settings_t`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Settings {
    pub staticmode: bool,
    pub directionalshading: bool,
    pub includedirectlighting: bool,
    pub blur: bool,
    pub normalizevectors: bool,
    pub floatcolors: i32,
    pub dlightparticlemultiplier: f32,
    pub hitmodels: bool,
    pub lightradiusscale: f32,
    pub maxbounce: i32,
    pub lightpathsize: f32,
    pub particlebounceintensity: f32,
    pub particleintensity: f32,
    pub maxphotons: i32,
    pub energyperphoton: f32,
    pub spacing: Vec3,
    pub rng_type: i32,
    pub rng_seed: i32,
    pub bounceminimumintensity2: f32,
    pub subsamples: i32,
}

/// PHOTON_MAX_PATHS
pub const MAX_PATHS: usize = 11;

/// `r_shadow_bouncegrid_photon_path_t`: a line of light
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Path {
    pub start: Vec3,
    pub end: Vec3,
    pub color: Vec3,
}

/// `r_shadow_bouncegrid_photon_t`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Photon {
    pub start: Vec3,
    pub end: Vec3,
    pub color: Vec3,
    pub bounceminimumintensity2: f32,
    pub startrefractiveindex: f32,
    pub numpaths: i32,
    pub paths: [Path; MAX_PATHS],
}

/// the first part of `r_shadow_bouncegrid_state_t`
#[repr(C)]
pub struct State {
    pub settings: Settings,
    pub capable: bool,
    pub allowdirectionalshading: bool,
    pub directional: bool,
    pub createtexture: bool,
    pub texture: *mut core::ffi::c_void,
    pub matrix: Matrix4x4,
    pub intensity: f32,
    pub lastupdatetime: f64,
    pub resolution: [i32; 3],
    pub numpixels: i32,
    pub pixelbands: i32,
    pub pixelsperband: i32,
    pub bytesperband: i32,
    pub spacing: Vec3,
    pub ispacing: Vec3,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub size: Vec3,
    pub highpixels_index: i32,
    pub highpixels: *mut f32,
    pub blurpixels: [*mut f32; 2],
    pub u8pixels: *mut u8,
    pub fp16pixels: *mut u16,
    pub numphotons: i32,
    pub photons: *mut Photon,
}

// engine/r_shadow.c asserts the same numbers
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Settings>() == 76 && offset_of!(Settings, floatcolors) == 8 && offset_of!(Settings, hitmodels) == 16);
    assert!(offset_of!(Settings, maxphotons) == 40 && offset_of!(Settings, spacing) == 48 && offset_of!(Settings, subsamples) == 72);
    assert!(size_of::<Path>() == 36 && size_of::<Photon>() == 444 && offset_of!(Photon, numpaths) == 44 && offset_of!(Photon, paths) == 48);
};
#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<State>() == 320 && offset_of!(State, createtexture) == 79 && offset_of!(State, matrix) == 88);
    assert!(offset_of!(State, lastupdatetime) == 160 && offset_of!(State, resolution) == 168 && offset_of!(State, numpixels) == 180);
    assert!(offset_of!(State, spacing) == 196 && offset_of!(State, mins) == 220 && offset_of!(State, size) == 244);
    assert!(offset_of!(State, highpixels) == 264 && offset_of!(State, fp16pixels) == 296 && offset_of!(State, photons) == 312);
};
