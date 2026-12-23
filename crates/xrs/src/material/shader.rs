// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c and engine/render.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The choice of a shader for a batch of surfaces: mode, permutation bits and blending. The first half of
//! `R_SetupShader_Surface`, without side effects.

use super::env::{gl, material as mf, render, Env, RSurface};
use super::texture::{allows, blendfunc_flags};
use crate::rsurf::state::{NEED_ALLOWMULTIDRAW, NEED_LIGHTMAP, NEED_NORMAL, NEED_TEXCOORD, NEED_VECTOR, NEED_VERTEX, NEED_VERTEXCOLOR};
use crate::sys::texture_s as texture_t;
use core::ffi::c_int;
use core::ptr::addr_of;

/// `rsurfacepass_t`
pub mod pass {
    use core::ffi::c_int;
    pub const BASE: c_int = 0;
    pub const BACKGROUND: c_int = 1;
    pub const RTLIGHT: c_int = 2;
    pub const DEFERREDGEOMETRY: c_int = 3;
}

/// `SHADERMODE_*`
pub mod mode {
    pub const GENERIC: u32 = 0;
    pub const VERTEXCOLOR: u32 = 4;
    pub const LIGHTMAP: u32 = 5;
    pub const LIGHTDIRECTIONMAP_MODELSPACE: u32 = 6;
    pub const LIGHTDIRECTIONMAP_TANGENTSPACE: u32 = 7;
    pub const LIGHTDIRECTIONMAP_FORCED_LIGHTMAP: u32 = 8;
    pub const LIGHTDIRECTIONMAP_FORCED_VERTEXCOLOR: u32 = 9;
    pub const LIGHTGRID: u32 = 10;
    pub const LIGHTDIRECTION: u32 = 11;
    pub const LIGHTSOURCE: u32 = 12;
    pub const REFRACTION: u32 = 13;
    pub const WATER: u32 = 14;
    pub const DEFERREDGEOMETRY: u32 = 15;
}

/// `SHADERPERMUTATION_*`
pub mod perm {
    pub const DIFFUSE: u32 = 1 << 0;
    pub const VERTEXTEXTUREBLEND: u32 = 1 << 1;
    pub const COLORMAPPING: u32 = 1 << 3;
    pub const FOGINSIDE: u32 = 1 << 5;
    pub const FOGOUTSIDE: u32 = 1 << 6;
    pub const FOGHEIGHTTEXTURE: u32 = 1 << 7;
    pub const FOGALPHAHACK: u32 = 1 << 8;
    pub const CUBEFILTER: u32 = 1 << 10;
    pub const GLOW: u32 = 1 << 11;
    pub const SPECULAR: u32 = 1 << 13;
    pub const REFLECTION: u32 = 1 << 15;
    pub const OFFSETMAPPING: u32 = 1 << 16;
    pub const RELIEFMAPPING: u32 = 1 << 17;
    pub const SHADOWMAP2D: u32 = 1 << 18;
    pub const SHADOWMAPVSDCT: u32 = 1 << 19;
    pub const SHADOWMAPORTHO: u32 = 1 << 20;
    pub const DEFERREDLIGHTMAP: u32 = 1 << 21;
    pub const ALPHAKILL: u32 = 1 << 22;
    pub const REFLECTCUBE: u32 = 1 << 23;
    pub const NORMALMAPSCROLLBLEND: u32 = 1 << 24;
    pub const BOUNCEGRID: u32 = 1 << 25;
    pub const BOUNCEGRIDDIRECTIONAL: u32 = 1 << 26;
    pub const TRIPPY: u32 = 1 << 27;
    pub const DEPTHRGB: u32 = 1 << 28;
    pub const ALPHAGEN_VERTEX: u32 = 1 << 29;
    pub const SKELETAL: u32 = 1 << 30;
    pub const OCCLUDE: u32 = 1 << 31;
}

/// what to draw a batch with
#[derive(Clone, Copy)]
pub struct Choice {
    pub mode: u32,
    pub permutation: u32,
    pub blendfunc: [c_int; 2],
    /// of the blendfunc: `allows::*`
    pub allows: u32,
    pub alphatocoverage: bool,
}

/// v if c, else nothing
#[inline(always)]
fn when(c: bool, v: u32) -> u32 {
    if c {
        v
    } else {
        0
    }
}

#[inline(always)]
fn length2(v: &[f32; 3]) -> f32 {
    v[0] * v[0] + v[1] * v[1] + v[2] * v[2]
}

/// the vertex arrays a surface shader needs (`BATCHNEED_*`)
#[inline(always)]
pub fn batchneed(rs: &RSurface) -> c_int {
    NEED_VERTEX
        | NEED_NORMAL
        | NEED_VECTOR
        | NEED_TEXCOORD
        | NEED_ALLOWMULTIDRAW
        | if rs.s.model.lightmapcolor4f.data.is_null() { 0 } else { NEED_VERTEXCOLOR }
        | if rs.s.uselightmaptexture { NEED_LIGHTMAP } else { 0 }
}

unsafe fn offsetmapping(env: &Env, t: &texture_t) -> u32 {
    const TEXF_ALPHA: c_int = 1;
    if *env.r_glsl_offsetmapping == 0 || !(t.offsetbias != 0.0 || (env.textureflags)(t.nmaptexture) & TEXF_ALPHA != 0) {
        return 0;
    }
    match *(addr_of!(t.offsetmapping) as *const c_int) {
        1 => perm::OFFSETMAPPING | when(*env.r_glsl_offsetmapping_reliefmapping != 0, perm::RELIEFMAPPING),
        2 => perm::OFFSETMAPPING,
        3 => perm::OFFSETMAPPING | perm::RELIEFMAPPING,
        _ => 0,
    }
}

unsafe fn fog(env: &Env) -> u32 {
    if !*env.fogenabled {
        0
    } else if !(*env.r_texture_fogheighttexture).is_null() {
        perm::FOGHEIGHTTEXTURE
    } else if (*env.fog).planeviewabove {
        perm::FOGOUTSIDE
    } else {
        perm::FOGINSIDE
    }
}

/// Selects a permutation of the lighting shader appropriate to this combination of texture, entity, light source and
/// fogging, with only the features needed. SHADERPERMUTATION_SKELETAL is added later, when the batch is prepared.
///
/// # Safety
/// `env` as the engine sets it up, with a current texture; a current rtlight for `pass::RTLIGHT`.
pub unsafe fn choose(env: &Env, diffuse: &[f32; 3], specular: &[f32; 3], pass: c_int, notrippy: bool, ui: bool) -> Choice {
    let rs = &*env.rsurface;
    let t = &*rs.s.texture;
    let flags = t.currentmaterialflags;
    let is = |flag: c_int| flags & flag != 0;
    let mut p = when(*env.r_trippy != 0 && !notrippy, perm::TRIPPY)
        | when(is(mf::ALPHATEST), perm::ALPHAKILL)
        | when(is(mf::OCCLUDE), perm::OCCLUDE)
        // todo: make generic
        | when(t.r_water_waterscroll[0] != 0.0 && t.r_water_waterscroll[1] != 0.0, perm::NORMALMAPSCROLLBLEND);
    const OVER: [c_int; 2] = [gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA];
    const REPLACE: [c_int; 2] = [gl::ONE, gl::ZERO];
    let vertexblend = when(is(mf::VERTEXTEXTUREBLEND), perm::VERTEXTEXTUREBLEND);
    let alphagen = when(is(mf::ALPHAGEN_VERTEX), perm::ALPHAGEN_VERTEX);
    let mode;
    let mut blendfunc = OVER;
    let mut alphatocoverage = false;
    match pass {
        pass::BACKGROUND => {
            // distorted background
            if is(mf::WATERSHADER) {
                mode = mode::WATER;
                p |= alphagen;
                if *env.r_wateralpha < 1.0 && is(mf::WATERALPHA) {
                    // this is the right thing to do for wateralpha
                    // (blending is right for entity alpha)
                    blendfunc = REPLACE;
                }
            } else if is(mf::REFRACTION) {
                mode = mode::REFRACTION;
                p |= alphagen;
            } else {
                mode = mode::GENERIC;
                p |= perm::DIFFUSE | perm::ALPHAKILL;
            }
        }
        pass::DEFERREDGEOMETRY => {
            // normalmap (deferred prepass), may use alpha test on diffuse
            mode = mode::DEFERREDGEOMETRY;
            p |= offsetmapping(env, t) | vertexblend;
            blendfunc = REPLACE;
        }
        pass::RTLIGHT => {
            // light source
            mode = mode::LIGHTSOURCE;
            p |= offsetmapping(env, t) | vertexblend | alphagen | fog(env);
            p |= when((*(rs.s.rtlight as *const crate::sys::rtlight_t)).currentcubemap != *env.r_texture_whitecube, perm::CUBEFILTER)
                | when(length2(diffuse) > 0.0, perm::DIFFUSE)
                | when(length2(specular) > 0.0, perm::SPECULAR | perm::DIFFUSE)
                | when(t.colormapping, perm::COLORMAPPING)
                | when(!t.reflectmasktexture.is_null(), perm::REFLECTCUBE);
            if *env.usingshadowmap2d {
                p |= perm::SHADOWMAP2D | when(*env.shadowmapvsdct, perm::SHADOWMAPVSDCT) | when(!(*env.r_shadow_shadowmap2ddepthbuffer).is_null(), perm::DEPTHRGB);
            }
            blendfunc = [gl::SRC_ALPHA, gl::ONE];
        }
        _ => {
            // what lightgrid, modellight and lightmapped surfaces have in common
            p |= offsetmapping(env, t) | vertexblend | alphagen;
            p |= when((!t.glowtexture.is_null() || !t.backgroundglowtexture.is_null()) && *env.r_hdr_glowintensity > 0.0 && *env.gl_lightmaps == 0, perm::GLOW)
                | when(t.colormapping, perm::COLORMAPPING)
                | when(is(mf::REFLECTION), perm::REFLECTION)
                | when(*env.usingdeferredprepass && !is(mf::BLENDED), perm::DEFERREDLIGHTMAP)
                | when(!t.reflectmasktexture.is_null(), perm::REFLECTCUBE);
            if *env.usingshadowmaportho && rs.s.ent_flags & render::NOSELFSHADOW == 0 {
                p |= perm::SHADOWMAPORTHO | perm::SHADOWMAP2D | when(!(*env.r_shadow_shadowmap2ddepthbuffer).is_null(), perm::DEPTHRGB);
            }
            if !(*env.bouncegrid_texture).is_null() && *env.drawworld && !notrippy {
                p |= perm::BOUNCEGRID | when(*env.bouncegrid_directional, perm::BOUNCEGRIDDIRECTIONAL);
            }
            if is(mf::LIGHTGRID) {
                // directional model lighting
                mode = mode::LIGHTGRID;
                p |= perm::DIFFUSE | when(!t.glosstexture.is_null() || !t.backgroundglosstexture.is_null(), perm::SPECULAR) | fog(env);
            } else if is(mf::MODELLIGHT) {
                // directional model lighting
                mode = mode::LIGHTDIRECTION;
                p |= when(length2(&t.render_modellight_diffuse) != 0.0, perm::DIFFUSE) | when(length2(&t.render_modellight_specular) > 0.0, perm::SPECULAR) | fog(env);
            } else {
                // lightmapped wall
                if !ui {
                    p |= fog(env);
                }
                let lightmap = rs.s.uselightmaptexture;
                let world = *env.worldmodel;
                let deluxe = *env.r_glsl_deluxemapping;
                mode = if deluxe >= 1 && lightmap && !world.is_null() && (*world).brushq3.deluxemapping {
                    // deluxemapping (light direction texture)
                    if (*world).brushq3.deluxemapping_modelspace {
                        mode::LIGHTDIRECTIONMAP_MODELSPACE
                    } else {
                        mode::LIGHTDIRECTIONMAP_TANGENTSPACE
                    }
                } else if deluxe >= 2 {
                    // fake deluxemapping (uniform light direction in tangentspace)
                    if lightmap {
                        mode::LIGHTDIRECTIONMAP_FORCED_LIGHTMAP
                    } else {
                        mode::LIGHTDIRECTIONMAP_FORCED_VERTEXCOLOR
                    }
                } else if lightmap {
                    // ordinary lightmapping (q1bsp, q3bsp)
                    mode::LIGHTMAP
                } else {
                    // ordinary vertex coloring (q3bsp)
                    mode::VERTEXCOLOR
                };
                if mode >= mode::LIGHTDIRECTIONMAP_MODELSPACE {
                    p |= perm::DIFFUSE | when(length2(&t.render_lightmap_specular) > 0.0, perm::SPECULAR);
                }
            }
            blendfunc = t.currentblendfunc;
            if *env.allowalphatocoverage && *env.r_transparent_alphatocoverage != 0 {
                // when using alphatocoverage, we don't need alphakill
                alphatocoverage = is(mf::ALPHATEST);
                p &= !perm::ALPHAKILL;
            }
        }
    }
    let allows = blendfunc_flags(blendfunc[0], blendfunc[1]);
    if allows & allows::ANYFOG == 0 {
        p &= !(perm::FOGHEIGHTTEXTURE | perm::FOGOUTSIDE | perm::FOGINSIDE);
    }
    p |= when(allows & allows::FOG_HACKALPHA != 0 && !ui, perm::FOGALPHAHACK);
    Choice { mode, permutation: p, blendfunc, allows, alphatocoverage }
}

/// whether fog only darkens what is blended this way
#[inline(always)]
pub fn allows_hack0(choice: &Choice) -> bool {
    choice.allows & allows::FOG_HACK0 != 0
}
