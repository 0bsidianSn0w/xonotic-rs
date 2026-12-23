// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c and engine/matrixlib.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! `R_SetupShader_Surface`: selects the shader for a batch of surfaces, prepares its vertices, and sets the uniforms
//! and textures.

use super::env::{material as mf, render, slot, unit, Env, RenderTarget, WaterPlane};
use super::shader::{self, allows_hack0, mode, pass, perm, Choice};
use super::uniforms::Uniforms;
use crate::matrix::Matrix4x4;
use crate::rsurf::tcmod::concat;
use crate::sys::{msurface_t, rtexture_t, rtlight_t, texture_s as texture_t};
use crate::v4::V4;
use core::ffi::c_int;
use core::ptr::addr_of;

/// `Matrix4x4_ToArrayFloatGL`: by columns
#[inline(always)]
pub fn columns(m: &Matrix4x4) -> [f32; 16] {
    let mut out = [0.0; 16];
    // Safety: 16 floats on both sides
    unsafe {
        let r = |i: usize| V4::load(m.m[i].as_ptr());
        for (i, c) in V4::transpose(r(0), r(1), r(2), r(3)).into_iter().enumerate() {
            c.store(out.as_mut_ptr().add(i * 4));
        }
    }
    out
}

/// `Matrix4x4_Normalize3`, the 3x3 part by columns
fn normalized_columns3(m: &Matrix4x4) -> [f32; 9] {
    let m = &m.m;
    let mut out = [0.0; 9];
    for i in 0..3 {
        let mut scale = ((m[0][i] * m[0][i] + m[1][i] * m[1][i] + m[2][i] * m[2][i]) as f64).sqrt();
        if scale != 0.0 {
            scale = 1.0 / scale;
        }
        for j in 0..3 {
            out[i * 3 + j] = (m[j][i] as f64 * scale) as f32;
        }
    }
    out
}

/// the uniforms of the light and the material's colours
#[inline(always)]
unsafe fn light_uniforms(env: &Env, u: &Uniforms, choice: &Choice, light: [&[f32; 3]; 3], ui: bool) {
    let rs = &(*env.rsurface).s;
    let t = &*rs.texture;
    let [ambient, diffuse, specular] = light;
    let specularpower = || [t.specularpower * if *env.r_shadow_glossexact != 0 { 0.25 } else { 1.0 } - 1.0];
    u.put(slot::SPECULAR_POWER, specularpower);
    if choice.mode == mode::LIGHTSOURCE {
        u.put(slot::MODEL_TO_LIGHT, || columns(&rs.entitytolight));
        u.put(slot::LIGHT_POSITION, || rs.entitylightorigin);
        u.put(slot::LIGHT_COLOR, || [1.0; 3]); // DEPRECATED
        u.put(slot::COLOR_AMBIENT, || *ambient);
        u.put(slot::COLOR_DIFFUSE, || *diffuse);
        u.put(slot::COLOR_SPECULAR, || *specular);
        // additive passes are only darkened by fog, not tinted
        u.put(slot::FOG_COLOR, || [0.0; 3]);
        return;
    }
    if choice.mode == mode::LIGHTDIRECTION {
        u.put(slot::COLOR_AMBIENT, || t.render_modellight_ambient);
        u.put(slot::COLOR_DIFFUSE, || t.render_modellight_diffuse);
        u.put(slot::COLOR_SPECULAR, || t.render_modellight_specular);
        u.put(slot::LIGHT_COLOR, || [1.0; 3]); // DEPRECATED
        u.put(slot::LIGHT_DIR, || t.render_modellight_lightdir_local);
    } else {
        u.put(slot::COLOR_AMBIENT, || t.render_lightmap_ambient);
        u.put(slot::COLOR_DIFFUSE, || t.render_lightmap_diffuse);
        u.put(slot::COLOR_SPECULAR, || t.render_lightmap_specular);
    }
    if choice.mode != mode::LIGHTGRID {
        u.put(slot::DEFERRED_MOD_DIFFUSE, || t.render_rtlight_diffuse);
        u.put(slot::DEFERRED_MOD_SPECULAR, || t.render_rtlight_specular);
    }
    if !ui {
        // additive passes are only darkened by fog, not tinted
        u.put(slot::FOG_COLOR, || if allows_hack0(choice) { [0.0; 3] } else { (*env.fog).color });
    }
}

/// the uniforms of water, refraction and reflection
#[inline(always)]
unsafe fn water_uniforms(env: &Env, u: &Uniforms, t: &texture_t) {
    let twice = |v: [f32; 2]| [v[0], v[1], v[0], v[1]];
    u.put(slot::DISTORT_SCALE_REFRACT_REFLECT, || {
        let (refract, reflect) = (*env.r_water_refractdistort * t.refractfactor, *env.r_water_reflectdistort * t.reflectfactor);
        [refract, refract, reflect, reflect]
    });
    u.put(slot::SCREEN_SCALE_REFRACT_REFLECT, || twice((*env.water).screenscale));
    u.put(slot::SCREEN_CENTER_REFRACT_REFLECT, || twice((*env.water).screencenter));
    let faded = |c: &[f32; 4]| [c[0], c[1], c[2], c[3] * t.currentalpha];
    u.put(slot::REFRACT_COLOR, || faded(&t.refractcolor4f));
    u.put(slot::REFLECT_COLOR, || faded(&t.reflectcolor4f));
    u.put(slot::REFLECT_FACTOR, || [t.reflectmax - t.reflectmin]);
    u.put(slot::REFLECT_OFFSET, || [t.reflectmin]);
    u.put(slot::NORMALMAP_SCROLL_BLEND, || t.r_water_waterscroll);
}

/// the uniforms that all surface shaders may have
#[inline(always)]
unsafe fn common_uniforms(env: &Env, u: &Uniforms, permutation: u32) {
    let rs = &(*env.rsurface).s;
    let t = &*rs.texture;
    u.put(slot::MODEL_TO_REFLECT_CUBE, || columns(&rs.matrix));
    u.put(slot::TEX_MATRIX, || columns(&*(addr_of!(t.currenttexmatrix) as *const Matrix4x4)));
    u.put(slot::BACKGROUND_TEX_MATRIX, || columns(&*(addr_of!(t.currentbackgroundtexmatrix) as *const Matrix4x4)));
    u.put(slot::SHADOW_MAP_MATRIX, || columns(&*env.shadowmapmatrix));
    let ortho = permutation & perm::SHADOWMAPORTHO != 0;
    u.put(slot::SHADOW_MAP_TEXTURE_SCALE, || if ortho { *env.modelshadowmap_texturescale } else { *env.lightshadowmap_texturescale });
    u.put(slot::SHADOW_MAP_PARAMETERS, || if ortho { *env.modelshadowmap_parameters } else { *env.lightshadowmap_parameters });

    u.put(slot::COLOR_GLOW, || t.render_glowmod);
    u.put(slot::ALPHA, || {
        let water = t.basematerialflags & mf::WATERSHADER != 0 && (*env.water).enabled && !*env.isoverlay;
        [t.currentalpha * if water { t.r_water_wateralpha } else { 1.0 }]
    });
    u.put(slot::EYE_POSITION, || rs.localvieworigin);
    u.put(slot::COLOR_PANTS, || if t.pantstexture.is_null() { [0.0; 3] } else { t.render_colormap_pants });
    u.put(slot::COLOR_SHIRT, || if t.shirttexture.is_null() { [0.0; 3] } else { t.render_colormap_shirt });
    u.put(slot::FOG_PLANE, || rs.fogplane);
    u.put(slot::FOG_PLANE_VIEW_DIST, || [rs.fogplaneviewdist]);
    u.put(slot::FOG_RANGE_RECIP, || [rs.fograngerecip]);
    u.put(slot::FOG_HEIGHT_FADE, || [rs.fogheightfade]);
    u.put(slot::OFFSET_MAPPING_SCALE_STEPS, || {
        let steps = if permutation & perm::RELIEFMAPPING != 0 { *env.r_glsl_offsetmapping_reliefmapping_steps } else { *env.r_glsl_offsetmapping_steps }.max(1);
        let refinesteps = (*env.r_glsl_offsetmapping_reliefmapping_refinesteps).max(1);
        [*env.r_glsl_offsetmapping_scale * t.offsetscale, steps as f32, (1.0 / steps as f64) as f32, refinesteps as f32]
    });
    u.put(slot::OFFSET_MAPPING_LOD_DISTANCE, || [*env.r_glsl_offsetmapping_lod_distance as f32 * *env.quality]);
    u.put(slot::OFFSET_MAPPING_BIAS, || [t.offsetbias]);
    u.put(slot::SCREEN_TO_DEPTH, || *env.screentodepth);
    u.put(slot::PIXEL_TO_SCREEN_TEX_COORD, || (*env.screentexturesize).map(|s| 1.0 / s as f32));
    u.put(slot::BOUNCE_GRID_MATRIX, || columns(&concat(&*env.bouncegrid_matrix, &rs.matrix)));
    u.put(slot::BOUNCE_GRID_INTENSITY, || [*env.bouncegrid_intensity * *env.colorscale]);
    let world = *env.worldmodel;
    if u.has(slot::LIGHT_GRID_MATRIX) && !world.is_null() {
        let to_grid = &*(addr_of!((*world).brushq3.lightgridworldtotexturematrix) as *const Matrix4x4);
        u.set(slot::LIGHT_GRID_MATRIX, columns(&concat(to_grid, &rs.matrix)));
        u.put(slot::LIGHT_GRID_NORMAL_MATRIX, || normalized_columns3(&rs.matrix));
    }
}

/// binds the textures whose samplers the program has
#[inline(always)]
unsafe fn textures(env: &Env, u: &Uniforms, pass: c_int, waterplane: *const WaterPlane) {
    let rs = &(*env.rsurface).s;
    let t = &*rs.texture;
    let units = &(**env.permutation).units;
    let bind = |i: usize, tex: *mut rtexture_t| {
        if u.units >> i & 1 != 0 {
            (env.texbind)(units[i] as u32, tex);
        }
    };
    let or = |a: *mut rtexture_t, b: *const *mut rtexture_t| if a.is_null() { *b } else { a };
    let target = |rt: *mut RenderTarget| if rt.is_null() { *env.r_texture_black } else { (*rt).colortexture };
    let background = pass == pass::BACKGROUND;

    // (the background pass has the camera's picture there; the C binds white first)
    bind(unit::FIRST, if background { target((*waterplane).camera) } else { *env.r_texture_white });
    bind(unit::SECOND, *env.r_texture_white);
    bind(unit::GAMMA_RAMPS, *env.r_texture_gammaramps);
    bind(unit::NORMAL, t.nmaptexture);
    bind(unit::COLOR, t.basetexture);
    bind(unit::GLOSS, t.glosstexture);
    bind(unit::GLOW, t.glowtexture);
    bind(unit::SECONDARY_NORMAL, t.backgroundnmaptexture);
    bind(unit::SECONDARY_COLOR, t.backgroundbasetexture);
    bind(unit::SECONDARY_GLOSS, t.backgroundglosstexture);
    bind(unit::SECONDARY_GLOW, t.backgroundglowtexture);
    bind(unit::PANTS, t.pantstexture);
    bind(unit::SHIRT, t.shirttexture);
    bind(unit::REFLECT_MASK, t.reflectmasktexture);
    bind(unit::REFLECT_CUBE, or(t.reflectcubetexture, env.r_texture_whitecube));
    bind(unit::FOG_HEIGHT_TEXTURE, *env.r_texture_fogheighttexture);
    bind(unit::FOG_MASK, *env.r_texture_fogattenuation);
    bind(unit::LIGHTMAP, or(rs.lightmaptexture as *mut rtexture_t, env.r_texture_white));
    bind(unit::DELUXEMAP, or(rs.deluxemaptexture as *mut rtexture_t, env.r_texture_blanknormalmap));
    bind(unit::ATTENUATION, *env.r_shadow_attenuationgradienttexture);
    if background {
        bind(unit::REFRACTION, target((*waterplane).refraction));
    }
    if !waterplane.is_null() {
        bind(unit::REFLECTION, target((*waterplane).reflection));
    }
    bind(unit::SCREEN_NORMAL_MAP, *env.r_shadow_prepassgeometrynormalmaptexture);
    bind(unit::SCREEN_DIFFUSE, *env.r_shadow_prepasslightingdiffusetexture);
    bind(unit::SCREEN_SPECULAR, *env.r_shadow_prepasslightingspeculartexture);
    let rtlight = rs.rtlight as *const rtlight_t;
    if !rtlight.is_null() || *env.usingshadowmaportho && rs.ent_flags & render::NOSELFSHADOW == 0 {
        bind(unit::SHADOW_MAP_2D, *env.r_shadow_shadowmap2ddepthtexture);
    }
    if !rtlight.is_null() {
        bind(unit::CUBE, (*rtlight).currentcubemap);
        bind(unit::CUBE_PROJECTION, *env.r_shadow_shadowmapvsdcttexture);
    }
    bind(unit::BOUNCE_GRID, *env.bouncegrid_texture);
    let world = *env.worldmodel;
    if !world.is_null() {
        bind(unit::LIGHT_GRID, (*world).brushq3.lightgridtexture);
    }
}

const BLACK: [f32; 3] = [0.0; 3];

/// one draw of a batch of surfaces, other than the batch itself
#[derive(Clone, Copy)]
pub struct Setup<'a> {
    /// ambient, diffuse and specular of the rtlight
    pub light: [&'a [f32; 3]; 3],
    pub pass: c_int,
    /// for `pass::BACKGROUND`, and for reflections
    pub waterplane: *const WaterPlane,
    pub notrippy: bool,
    pub ui: bool,
}

impl Setup<'_> {
    pub const BASE: Setup<'static> = Setup { light: [&BLACK; 3], pass: pass::BASE, waterplane: core::ptr::null(), notrippy: false, ui: false };
}

/// Makes everything ready for RSurf_DrawBatch.
///
/// # Safety
/// `env` as the engine sets it up, with a current texture; `list` has `count` surfaces of the active model.
pub unsafe fn surface(env: &Env, setup: Setup, count: c_int, list: *const *const msurface_t) {
    let rsurface = env.rsurface;
    let choice = shader::choose(env, setup.light[1], setup.light[2], setup.pass, setup.notrippy, setup.ui);
    (env.blendfunc)(choice.blendfunc[0], choice.blendfunc[1]);
    if *env.allowalphatocoverage {
        (env.alphatocoverage)(choice.alphatocoverage);
    }
    (env.prepare)(&mut (*rsurface).s, env.rsurf_env, shader::batchneed(&*rsurface), count, list);
    (env.uploadbuffers)();
    // this has to be after the batch is prepared
    let skeletal = !(*rsurface).s.batchskeletaltransform3x4buffer.is_null();
    let permutation = choice.permutation | if skeletal { perm::SKELETAL } else { 0 };
    (env.setpermutation)(choice.mode, permutation as u64);
    if skeletal && (**env.permutation).ubiloc >= 0 {
        (env.bindskeleton)();
    }
    let u = Uniforms::current(env);
    light_uniforms(env, &u, &choice, setup.light, setup.ui);
    if choice.mode != mode::LIGHTSOURCE {
        water_uniforms(env, &u, &*(*rsurface).s.texture);
    }
    common_uniforms(env, &u, permutation);
    textures(env, &u, setup.pass, setup.waterplane);
}

/// `R_SetupShader_Surface`
///
/// # Safety
/// As `surface`; the colours are 3 floats each, `waterplane` is one of `r_fb.water.waterplanes` or null.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_setup_surface(
    env: *const Env, ambient: *const [f32; 3], diffuse: *const [f32; 3], specular: *const [f32; 3], pass: c_int, count: c_int, list: *const *const msurface_t,
    waterplane: *const WaterPlane, notrippy: bool, ui: bool,
) {
    surface(&*env, Setup { light: [&*ambient, &*diffuse, &*specular], pass, waterplane, notrippy, ui }, count, list);
}
