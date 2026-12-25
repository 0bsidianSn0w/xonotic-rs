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

//! Selecting a shader program (`R_SetupShader_SetPermutationGLSL` and the shader cache behind it), and the shaders
//! that need little setup: `R_SetupShader_Generic`, `R_SetupShader_DepthOrShadow`, `R_SetupShader_DeferredLight`.
//!
//! Compiling a program stays in C. The hash table is the engine's too, r_glsl_restart empties it.

use crate::glstate::invert_full;
use crate::material::env::{self as material, slot, unit, Permutation};
use crate::material::setup::columns;
use crate::material::shader::{mode, perm};
use crate::material::uniforms::Uniforms;
use crate::matrix::Matrix4x4;
use crate::sys::{memexpandablearray_t, rtexture_t, rtlight_t};
use core::ffi::{c_int, c_uint, c_void};
use core::ptr::addr_of;

const MODE_DEPTH_OR_SHADOW: c_uint = 2;
const MODE_DEFERREDLIGHTSOURCE: c_uint = 16;
const MODES: usize = 17;
const HASHSIZE: usize = 256;
/// SHADERPERMUTATION_COUNT
const FEATURES: u32 = 32;

const VIEWTINT: u32 = 1 << 2;
const GAMMARAMPS: u32 = 1 << 9;

/// xrs_program_env_t
#[repr(C)]
pub struct Env {
    pub material: *const material::Env,
    /// r_glsl_permutation, the program in use
    pub current: *mut *mut Permutation,
    /// r_glsl_permutationhash: linked lists of the programs asked for so far, by mode and features
    pub hash: *mut [[*mut Permutation; HASHSIZE]; MODES],
    pub records: *mut memexpandablearray_t,
    /// Mem_ExpandableArray_AllocRecord, zero-filled
    pub allocrecord: unsafe extern "C" fn(*mut memexpandablearray_t) -> *mut c_void,
    /// says in the console that a program gets compiled
    pub announce: unsafe extern "C" fn(c_uint, u64),
    /// R_GLSL_CompilePermutation, does nothing if the record was compiled before
    pub compile: unsafe extern "C" fn(*mut Permutation, c_uint, u64),
    /// address of the function pointer
    pub useprogram: *const unsafe extern "C" fn(c_uint),
    pub modelviewprojection: *const [f32; 16],
    pub modelview: *const [f32; 16],
    pub clienttime: *const f64,
    /// v_glslgamma_2d.integer
    pub glslgamma2d: *const c_int,
    pub srgb2d: *const bool,
    pub trivialgamma: *const bool,
    pub viewmatrix: *const Matrix4x4,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<Env>() == 15 * 8);

#[inline(always)]
unsafe fn is(p: *const Permutation, mode: c_uint, permutation: u64) -> bool {
    (*p).mode == mode && (*p).permutation == permutation
}

/// `R_GLSL_FindPermutation`: the record of a program, a new one if nothing asked for it before
unsafe fn find(env: &Env, mode: c_uint, permutation: u64) -> *mut Permutation {
    let first = &mut (*env.hash)[mode as usize][permutation.wrapping_mul(0x1021) as usize % HASHSIZE];
    let mut p = *first;
    while !p.is_null() {
        if is(p, mode, permutation) {
            return p;
        }
        p = (*p).hashnext;
    }
    p = (env.allocrecord)(env.records) as *mut Permutation;
    (*p).mode = mode;
    (*p).permutation = permutation;
    (*p).hashnext = *first;
    *first = p;
    p
}

/// Makes `perm`, which has no program yet, or the closest thing that works the current one. Returns whether there is
/// a program.
#[cold]
unsafe fn compile(env: &Env, perm: *mut Permutation, mode: c_uint, mut permutation: u64) -> bool {
    if !(*perm).compiled {
        (env.announce)(mode, permutation);
        (env.compile)(perm, mode, permutation);
    }
    if (*perm).program != 0 {
        return true;
    }
    // Leave out features until a program works, from the last one on. As upstream, the simpler program is compiled
    // into the record of the one asked for (if that was not compiled yet) and not into its own, so this ends at a
    // program that something else asked for before.
    for i in (0..FEATURES).rev() {
        let feature = 1u64 << i;
        if permutation & feature == 0 {
            continue;
        }
        permutation -= feature;
        let simpler = find(env, mode, permutation);
        *env.current = simpler;
        if !(*simpler).compiled {
            (env.compile)(perm, mode, permutation);
        }
        if (*simpler).program != 0 {
            return true;
        }
    }
    *env.current = find(env, mode, permutation);
    false
}

/// `R_SetupShader_SetPermutationGLSL`: selects a program and sets the uniforms they all have.
///
/// # Safety
/// `env` as the engine sets it up, `mode` a SHADERMODE.
pub(super) unsafe fn select(env: &Env, mode: c_uint, permutation: u64) {
    let current = *env.current;
    // Most often it is the one in use, which the hash table would find too, after a cache miss or two
    if current.is_null() || !is(current, mode, permutation) {
        let perm = find(env, mode, permutation);
        *env.current = perm;
        if (*perm).program == 0 && !compile(env, perm, mode, permutation) {
            // the entire mode is broken
            (*env.useprogram)(0);
            return;
        }
        (*env.useprogram)((**env.current).program as c_uint);
    }
    let uniforms = Uniforms::current(&*env.material);
    uniforms.put(slot::MODEL_VIEW_PROJECTION_MATRIX, || *env.modelviewprojection);
    uniforms.put(slot::MODEL_VIEW_MATRIX, || *env.modelview);
    uniforms.put(slot::CLIENT_TIME, || [*env.clienttime as f32]);
}

/// binds a texture if the current program has the sampler
#[inline(always)]
pub(super) unsafe fn bind(env: &Env, unit: usize, texture: *mut rtexture_t) {
    let unit = (**env.current).units[unit];
    if unit >= 0 {
        ((*env.material).texbind)(unit as c_uint, texture);
    }
}

unsafe fn no_alphatocoverage(env: &Env) {
    let material = &*env.material;
    if *material.allowalphatocoverage {
        (material.alphatocoverage)(false);
    }
}

unsafe fn trippy(env: &Env, notrippy: bool) -> u32 {
    if *(*env.material).r_trippy != 0 && !notrippy { perm::TRIPPY } else { 0 }
}

/// # Safety
/// As [`select`]
#[no_mangle]
pub unsafe extern "C" fn xrs_program_select(env: *const Env, mode: c_uint, permutation: u64) {
    select(&*env, mode, permutation);
}

/// `R_SetupShader_Generic`: vertex colors and maybe a texture
///
/// # Safety
/// `env` as the engine sets it up.
#[no_mangle]
pub unsafe extern "C" fn xrs_program_generic(env: *const Env, texture: *mut rtexture_t, usegamma: bool, notrippy: bool, suppresstexalpha: bool) {
    let env = &*env;
    let gammaramps = *(*env.material).r_texture_gammaramps;
    let mut permutation = trippy(env, notrippy) | VIEWTINT;
    if !texture.is_null() {
        permutation |= perm::DIFFUSE;
    }
    if usegamma && *env.glslgamma2d != 0 && !*env.srgb2d && !gammaramps.is_null() && !*env.trivialgamma {
        permutation |= GAMMARAMPS;
    }
    if suppresstexalpha {
        permutation |= perm::REFLECTCUBE;
    }
    no_alphatocoverage(env);
    select(env, mode::GENERIC, permutation as u64);
    bind(env, unit::FIRST, texture);
    bind(env, unit::GAMMA_RAMPS, gammaramps);
}

/// `R_SetupShader_DepthOrShadow`
///
/// # Safety
/// `env` as the engine sets it up.
#[no_mangle]
pub unsafe extern "C" fn xrs_program_depth(env: *const Env, notrippy: bool, depthrgb: bool, skeletal: bool) {
    let env = &*env;
    let mut permutation = trippy(env, notrippy);
    if depthrgb {
        permutation |= perm::DEPTHRGB;
    }
    if skeletal {
        permutation |= perm::SKELETAL;
    }
    no_alphatocoverage(env);
    select(env, MODE_DEPTH_OR_SHADOW, permutation as u64);
    let material = &*env.material;
    if (**env.current).ubiloc >= 0 && !(*material.rsurface).s.batchskeletaltransform3x4buffer.is_null() {
        (material.bindskeleton)();
    }
}

/// `R_SetupShader_DeferredLight`
///
/// # Safety
/// `env` as the engine sets it up, `rtlight` valid, `rsurface.rtlight` too.
#[no_mangle]
pub unsafe extern "C" fn xrs_program_deferredlight(env: *const Env, rtlight: *const rtlight_t) {
    let (env, light) = (&*env, &*rtlight);
    let m = &*env.material;
    let mut permutation = 0;
    if light.currentcubemap != *m.r_texture_whitecube {
        permutation |= perm::CUBEFILTER;
    }
    if light.diffusescale > 0.0 {
        permutation |= perm::DIFFUSE;
    }
    if light.specularscale > 0.0 && *m.r_shadow_gloss > 0 {
        permutation |= perm::SPECULAR | perm::DIFFUSE;
    }
    if *m.usingshadowmap2d {
        permutation |= perm::SHADOWMAP2D;
        if *m.shadowmapvsdct {
            permutation |= perm::SHADOWMAPVSDCT;
        }
        if !(*m.r_shadow_shadowmap2ddepthbuffer).is_null() {
            permutation |= perm::DEPTHRGB;
        }
    }
    no_alphatocoverage(env);
    select(env, MODE_DEFERREDLIGHTSOURCE, permutation as u64);

    let view = &*env.viewmatrix;
    let color = |scale: f32| light.currentcolor.map(|c| c * scale);
    let uniforms = Uniforms::current(m);
    uniforms.put(slot::LIGHT_POSITION, || view.transform(&light.shadoworigin));
    // from view space (camera) to light space (cubemap)
    uniforms.put(slot::VIEW_TO_LIGHT, || columns(&invert_full(&view.concat(&*(addr_of!(light.matrix_lighttoworld) as *const Matrix4x4)))));
    uniforms.put(slot::DEFERRED_COLOR_AMBIENT, || color(light.ambientscale));
    uniforms.put(slot::DEFERRED_COLOR_DIFFUSE, || color(light.diffusescale));
    uniforms.put(slot::DEFERRED_COLOR_SPECULAR, || color(light.specularscale));
    uniforms.put(slot::SHADOW_MAP_TEXTURE_SCALE, || *m.lightshadowmap_texturescale);
    uniforms.put(slot::SHADOW_MAP_PARAMETERS, || *m.lightshadowmap_parameters);
    uniforms.put(slot::SPECULAR_POWER, || {
        let exponent = if *m.r_shadow_gloss == 2 { *m.r_shadow_gloss2exponent } else { *m.r_shadow_glossexponent };
        [exponent * if *m.r_shadow_glossexact != 0 { 0.25 } else { 1.0 } - 1.0]
    });
    uniforms.put(slot::SCREEN_TO_DEPTH, || *m.screentodepth);
    uniforms.put(slot::PIXEL_TO_SCREEN_TEX_COORD, || (*m.screentexturesize).map(|n| 1.0 / n as f32));

    bind(env, unit::ATTENUATION, *m.r_shadow_attenuationgradienttexture);
    bind(env, unit::SCREEN_NORMAL_MAP, *m.r_shadow_prepassgeometrynormalmaptexture);
    if (**env.current).units[unit::CUBE] >= 0 {
        bind(env, unit::CUBE, (*((*m.rsurface).s.rtlight as *const rtlight_t)).currentcubemap);
    }
    bind(env, unit::SHADOW_MAP_2D, *m.r_shadow_shadowmap2ddepthtexture);
    bind(env, unit::CUBE_PROJECTION, *m.r_shadow_shadowmapvsdcttexture);
}
