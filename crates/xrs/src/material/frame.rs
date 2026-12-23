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

//! Once per frame: fog, and what cvars say about the scene.

use super::env::{bound, max, Env};
use core::ffi::{c_int, c_uchar};
use core::ptr::addr_of_mut;

/// `R_UpdateFog`, after Nehahra's own fog.
///
/// # Safety
/// `env` as the engine sets it up.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_update_fog(env: *const Env) {
    let env = &*env;
    // (the callbacks write to it too, so there is no reference to all of it)
    let fog = env.fog;
    (*fog).alpha = bound(0.0, (*fog).alpha, 1.0);
    (*fog).start = max(0.0, (*fog).start);
    let least = (*fog).start as f64 + 0.01;
    (*fog).end = if least > (*fog).end as f64 { least as f32 } else { (*fog).end };
    let density = (*fog).density;

    *env.fogenabled = density != 0.0 && *env.r_drawfog != 0;
    if *env.fogenabled {
        // this is the point where the fog reaches 0.9986 alpha, which we
        // consider a good enough cutoff point for the texture
        // (0.9986 * 256 == 255.6)
        let range = if *env.r_fog_exp2 != 0 { 32.0 / (density * density) } else { 2048.0 / density } + (*fog).start;
        (*fog).range = bound((*fog).start, range, (*fog).end);
        (*fog).rangerecip = 1.0 / (*fog).range;
        (*fog).masktabledistmultiplier = 1024.0 * (*fog).rangerecip;
        (env.fogheighttexture)();
        // update the fog texture
        if (*fog).masktable_start != (*fog).start || (*fog).masktable_alpha != (*fog).alpha || (*fog).masktable_density != density || (*fog).masktable_range != (*fog).range {
            (env.fogtexture)();
        }
        let height = env.fogheight;
        (*height).texcoordscale = 1.0 / max(0.125, (*fog).fadedepth);
        (*height).tablescale = (*height).tablesize as f32 * (*height).texcoordscale;
    }

    if density != 0.0 {
        let plane = [0.0, 0.0, 1.0, -(*fog).height];
        let view = &*env.view_origin;
        (*fog).plane = plane;
        (*fog).planeviewdist = plane[0] * view[0] + plane[1] * view[1] + plane[2] * view[2] + plane[3];
        (*fog).planeviewabove = (*fog).planeviewdist >= 0.0;
        (*fog).heightfade = -0.5 / max(0.125, (*fog).fadedepth);
        //   color.rgb *= ContrastBoost * SceneBrightness;
        let scale = *env.colorscale;
        *addr_of_mut!((*fog).color) = [(*fog).red, (*fog).green, (*fog).blue].map(|c| bound(0.0, c * scale, 1.0));
    }
}

/// What `R_UpdateVariables` sets from cvars and the world (xrs_scenevars_t)
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SceneVars {
    // the results
    pub farclip: f64,
    pub nearclip: f64,
    pub ambientintensity: f32,
    pub lightmapintensity: f32,
    pub rtworld: bool,
    pub rtworldshadows: bool,
    pub rtdlight: bool,
    pub rtdlightshadows: bool,
    pub gpuskeletal: bool,
    // is there a world, is it a q3bsp
    pub world: bool,
    pub q3bsp: bool,
    pub stencil: bool,
    pub gl32: bool,
    // cvars
    pub ambient: f32,
    pub farclip_base: f32,
    pub farclip_world: f32,
    pub nearclip_cvar: f32,
    pub rtworld_lightmaps: f32,
    pub rtworld_cvar: c_int,
    pub rtworldshadows_cvar: c_int,
    pub rtdlight_cvar: c_int,
    pub rtdlightshadows_cvar: c_int,
    pub flashblend: c_int,
    pub dynamic: c_int,
    pub showsurfaces: c_int,
    pub skeletal: c_int,
    // the world's
    pub radius: f32,
    pub lightmapscale: f32,
    /// of lightstyle 0
    pub stylevalue: f32,
}

const _: () = assert!(core::mem::size_of::<SceneVars>() == 104);

impl SceneVars {
    fn update(&mut self) {
        self.ambientintensity = self.ambient * (1.0 / 64.0);
        self.farclip = self.farclip_base as f64;
        if self.world {
            self.farclip += (self.radius * self.farclip_world * 2.0) as f64;
        }
        let (least, most) = (0.001f32, self.farclip - 1.0);
        self.nearclip = if self.nearclip_cvar < least || self.nearclip_cvar.is_nan() {
            least as f64
        } else if (self.nearclip_cvar as f64) < most {
            self.nearclip_cvar as f64
        } else {
            most
        };
        self.rtworld = self.rtworld_cvar != 0;
        self.rtworldshadows = self.rtworldshadows_cvar != 0 && self.stencil;
        self.rtdlight = self.rtdlight_cvar != 0 && self.flashblend == 0 && self.dynamic != 0;
        self.rtdlightshadows = self.rtdlight && self.rtdlightshadows_cvar != 0 && self.stencil;
        self.lightmapintensity = if self.rtworld { self.rtworld_lightmaps } else { 1.0 };
        if self.world {
            self.lightmapintensity *= self.lightmapscale;
            // Apply the default lightstyle to the lightmap even on q3bsp
            if self.q3bsp {
                self.lightmapintensity *= self.stylevalue;
            }
        }
        if self.showsurfaces != 0 {
            self.rtworld = false;
            self.rtworldshadows = false;
            self.rtdlight = false;
            self.rtdlightshadows = false;
            self.lightmapintensity = 0.0;
        }
        self.gpuskeletal = self.gl32 && self.skeletal != 0 && self.showsurfaces == 0;
    }
}

/// # Safety
/// `vars` is valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_scenevars(vars: *mut SceneVars) {
    (*vars).update();
}

/// The gamma ramps as a texture: `n` reds, greens and blues to bytes in the order blue, green, red, 0.
///
/// # Safety
/// `ramp` has `3 * n` elements, `bgra` has `4 * n`.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_gammaramps(ramp: *const u16, n: usize, bgra: *mut c_uchar) {
    let ramp = core::slice::from_raw_parts(ramp, n * 3);
    let byte = |v: u16| (v as f64 * 255.0 / 65535.0 + 0.5) as u8;
    for (i, out) in core::slice::from_raw_parts_mut(bgra as *mut [u8; 4], n).iter_mut().enumerate() {
        *out = [byte(ramp[i + 2 * n]), byte(ramp[i + n]), byte(ramp[i]), 0];
    }
}
