// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c and engine/mathlib.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! `R_GetCurrentTexture`: everything about a material that depends on the entity, the time, the view or cvars.

use super::env::{gl, material as mf, render, Env, RSurface};
use crate::matrix::Matrix4x4;
use crate::rsurf::tcmod::xrs_rsurf_tcmod;
use crate::rsurf::wave::{c_int_from, floor};
use crate::sys::{matrix4x4_t, q3shaderinfo_layer_tcmod_t, rtexture_t, skinframe_s, texture_s as texture_t, texture_shaderpass_s};
use core::ffi::{c_int, c_void};
use core::ptr::{addr_of, addr_of_mut, null_mut};

/// what a blendfunc allows (`BLENDFUNC_ALLOWS_*`)
pub mod allows {
    pub const COLORMOD: u32 = 1;
    pub const FOG: u32 = 2;
    pub const FOG_HACK0: u32 = 4;
    pub const FOG_HACKALPHA: u32 = 8;
    pub const ANYFOG: u32 = FOG | FOG_HACK0 | FOG_HACKALPHA;
}

/// `R_BlendFuncFlags`.
///
/// A blendfunc allows colormod if it can never keep the destination pixel as it is, or still can with a colormod.
/// It allows fog if blend(fog(src), fog(dst)) == fog(blend(src, dst)). (From the output of fogeval.pl.)
#[inline]
pub fn blendfunc_flags(src: c_int, dst: c_int) -> u32 {
    use allows::*;
    use gl::*;
    match (src, dst) {
        (DST_COLOR, ONE_MINUS_SRC_ALPHA | SRC_ALPHA | SRC_COLOR | ZERO) => 0,
        (ONE_MINUS_SRC_ALPHA | ONE_MINUS_SRC_COLOR | ZERO, SRC_COLOR) => 0,
        (DST_ALPHA | ONE | ONE_MINUS_DST_ALPHA | ONE_MINUS_SRC_ALPHA | SRC_ALPHA, ONE) => COLORMOD | FOG_HACK0,
        (ONE, ONE_MINUS_SRC_ALPHA) => COLORMOD | FOG_HACKALPHA,
        (DST_ALPHA, ONE_MINUS_DST_ALPHA)
        | (DST_COLOR, ONE_MINUS_SRC_COLOR)
        | (ONE, ZERO)
        | (ONE_MINUS_DST_ALPHA, DST_ALPHA)
        | (ONE_MINUS_DST_COLOR, SRC_COLOR)
        | (ONE_MINUS_SRC_ALPHA, SRC_ALPHA)
        | (SRC_ALPHA, ONE_MINUS_SRC_ALPHA)
        | (ZERO, ONE) => COLORMOD | FOG,
        _ => COLORMOD,
    }
}

/// `(unsigned int)x` as gcc compiles it for x86-64: the low half of a conversion to 64 bits
#[inline(always)]
fn c_uint_from(x: f64) -> u32 {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use core::arch::x86_64::*;
        _mm_cvttsd_si64(_mm_set_sd(x)) as u32
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        x as u32
    }
}

/// `LoopingFrameNumberFromDouble` for at least one frame. A time that isn't finite gives frame 0 (the C reads outside
/// of the array).
#[inline]
fn looping_frame(t: f64, frames: c_int) -> usize {
    let frame = c_int_from(t - floor(t / frames as f64) * frames as f64);
    if frame >= 0 && frame < frames {
        frame as usize
    } else {
        0
    }
}

/// the frame of an animated shader pass
unsafe fn pass_frame(pass: &texture_shaderpass_s, time: f64) -> *mut skinframe_s {
    if pass.numframes <= 0 {
        // the C takes the time as the index here
        return pass.skinframes[0];
    }
    pass.skinframes[looping_frame(time * pass.framerate as f64, pass.numframes).min(pass.skinframes.len() - 1)]
}

/// `x % total` as an index. Negative frames give 0 (the C reads outside of the array), and so does a total of 0
/// (the C dies).
#[inline]
fn anim_frame(x: c_int, total: c_int) -> usize {
    x.checked_rem(total).unwrap_or(0).clamp(0, 9) as usize
}

/// Which texture stands in for `t`: the entity's skin, then its place in the animation (q1bsp and q2bsp).
unsafe fn animated(rs: &RSurface, mut t: *mut texture_t) -> *mut texture_t {
    let model = &*(*rs.entity).model;
    let time = rs.s.shadertime;
    let mut skin = rs.s.ent_skinnum;
    if skin as u32 >= model.numskins as u32 {
        skin = 0;
    }
    if !model.skinscenes.is_null() {
        let scene = &*model.skinscenes.offset(skin as isize);
        skin = scene.firstframe;
        if scene.framecount > 1 {
            skin = skin.wrapping_add((c_uint_from(time * scene.framerate as f64) % scene.framecount as u32) as c_int);
        }
    }
    if skin > 0 {
        t = t.offset(skin as isize * model.num_surfaces as isize);
    }
    let tex = &*t;
    if tex.animated == 0 {
        return t;
    }
    // use an alternate animation if the entity's frame is not 0,
    // and only if the texture has an alternate animation
    if tex.animated == 2 {
        // q2bsp
        return tex.anim_frames[0][anim_frame((*rs.entity).framegroupblend[0].frame, tex.anim_total[0])];
    }
    let set = (rs.s.ent_alttextures != 0 && tex.anim_total[1] != 0) as usize;
    let total = tex.anim_total[set];
    tex.anim_frames[set][if total >= 2 { anim_frame(c_int_from(time * 5.0), total) } else { 0 }]
}

/// the colours of one material: `render_glowmod` to `render_rtlight_specular` of `texture_t`
#[derive(Clone, Copy)]
struct Colors {
    glowmod: [f32; 3],
    modellight_ambient: [f32; 3],
    modellight_diffuse: [f32; 3],
    modellight_lightdir_world: [f32; 3],
    modellight_lightdir_local: [f32; 3],
    modellight_specular: [f32; 3],
    lightmap_ambient: [f32; 3],
    lightmap_diffuse: [f32; 3],
    lightmap_specular: [f32; 3],
    rtlight_diffuse: [f32; 3],
    rtlight_specular: [f32; 3],
}

impl Colors {
    /// black, lit from above
    fn unlit(glowmod: [f32; 3]) -> Colors {
        let (none, up) = ([0.0; 3], [0.0, 0.0, 1.0]);
        Colors {
            glowmod,
            modellight_ambient: none,
            modellight_diffuse: none,
            modellight_lightdir_world: up,
            modellight_lightdir_local: up,
            modellight_specular: none,
            lightmap_ambient: none,
            lightmap_diffuse: none,
            lightmap_specular: none,
            rtlight_diffuse: none,
            rtlight_specular: none,
        }
    }

    unsafe fn store(&self, t: *mut texture_t) {
        (*t).render_glowmod = self.glowmod;
        (*t).render_modellight_ambient = self.modellight_ambient;
        (*t).render_modellight_diffuse = self.modellight_diffuse;
        (*t).render_modellight_lightdir_world = self.modellight_lightdir_world;
        (*t).render_modellight_lightdir_local = self.modellight_lightdir_local;
        (*t).render_modellight_specular = self.modellight_specular;
        (*t).render_lightmap_ambient = self.lightmap_ambient;
        (*t).render_lightmap_diffuse = self.lightmap_diffuse;
        (*t).render_lightmap_specular = self.lightmap_specular;
        (*t).render_rtlight_diffuse = self.rtlight_diffuse;
        (*t).render_rtlight_specular = self.rtlight_specular;
    }
}

/// Decides which type of lighting a surface gets, and its colours.
unsafe fn lighting(env: &Env, rs: &RSurface, t: &texture_t, flags: &mut c_int) -> Colors {
    let ent = &*rs.entity;
    let scale = *env.colorscale;
    let scaled = |c: &[f32; 3]| c.map(|c| c * scale);
    // 2x brightness because bsp files have 0-2 colors as 0-1
    let doubled = |c: &[f32; 3]| c.map(|c| c * 2.0 * scale);
    if ent.render_modellight_forced {
        *flags |= mf::MODELLIGHT;
    }
    if ent.render_rtlight_disabled {
        *flags |= mf::NORTLIGHT;
    }
    if ent.render_lightgrid {
        *flags |= mf::LIGHTGRID;
    }
    let mut colors;
    if *flags & mf::CUSTOMBLEND != 0 && blendfunc_flags(t.customblendfunc[0], t.customblendfunc[1]) & allows::COLORMOD == 0 {
        // some CUSTOMBLEND blendfuncs are too weird, we have to ignore colormod and view colorscale
        *flags = (*flags | mf::MODELLIGHT | mf::NORTLIGHT) & !mf::LIGHTGRID;
        colors = Colors::unlit(ent.glowmod);
        colors.modellight_ambient = [1.0; 3];
    } else {
        colors = Colors::unlit(scaled(&ent.render_glowmod));
        if *flags & mf::FULLBRIGHT != 0 || rs.s.ent_flags & render::LIGHT == 0 {
            // fullbright is basically MATERIALFLAG_MODELLIGHT but with ambient locked to 1,1,1 and no shading
            *flags = (*flags | mf::NORTLIGHT | mf::MODELLIGHT) & !mf::LIGHTGRID;
            colors.modellight_ambient = scaled(&ent.render_fullbright);
        } else {
            colors.rtlight_diffuse = scaled(&ent.render_rtlight_diffuse);
            colors.rtlight_specular = scaled(&ent.render_rtlight_specular);
            let lightgrid = *flags & mf::LIGHTGRID != 0;
            if !lightgrid && (rs.s.ent_flags & (render::DYNAMICMODELLIGHT | render::CUSTOMIZEDMODELLIGHT) != 0 || rs.s.model.texcoordlightmap2f.data.is_null()) {
                // ambient + single direction light (modellight)
                *flags |= mf::MODELLIGHT;
                colors.modellight_lightdir_world = ent.render_modellight_lightdir_world;
                colors.modellight_lightdir_local = ent.render_modellight_lightdir_local;
                colors.modellight_ambient = scaled(&ent.render_modellight_ambient);
                colors.modellight_diffuse = scaled(&ent.render_modellight_diffuse);
                colors.modellight_specular = scaled(&ent.render_modellight_specular);
            } else {
                // lightmap or light grid
                if lightgrid {
                    *flags &= !mf::MODELLIGHT;
                }
                colors.lightmap_ambient = scaled(&ent.render_lightmap_ambient);
                colors.lightmap_diffuse = doubled(&ent.render_lightmap_diffuse);
                colors.lightmap_specular = doubled(&ent.render_lightmap_specular);
            }
        }
    }
    if *flags & mf::VERTEXCOLOR != 0 {
        // since MATERIALFLAG_VERTEXCOLOR uses the lightmapcolor4f vertex
        // attribute, we punt it to the lightmap path and hope for the best,
        // but lighting doesn't work.
        //
        // FIXME: this is fine for effects but CSQC polygons should be subject
        // to lighting.
        *flags &= !(mf::MODELLIGHT | mf::LIGHTGRID);
        colors = Colors::unlit(scaled(&ent.render_glowmod));
        colors.lightmap_diffuse = scaled(&ent.render_fullbright);
    }
    colors
}

/// how the surface is blended, sorted and culled
unsafe fn blending(env: &Env, rs: &RSurface, t: &texture_t, alpha: f32, mut flags: c_int) -> c_int {
    let ent_flags = rs.s.ent_flags;
    if ent_flags & render::ADDITIVE != 0 {
        flags |= mf::ADD | mf::BLENDED | mf::NOSHADOW;
    } else if alpha < 1.0 {
        flags |= mf::ALPHA | mf::BLENDED | mf::NOSHADOW;
    }
    // LadyHavoc: prevent bugs where code checks add or alpha at higher priority than customblend by clearing these flags
    if flags & mf::CUSTOMBLEND != 0 {
        flags &= !(mf::ADD | mf::ALPHA);
    }
    if ent_flags & render::DOUBLESIDED != 0 {
        flags |= mf::NOSHADOW | mf::NOCULLFACE;
    }
    if ent_flags & (render::NODEPTHTEST | render::VIEWMODEL) != 0 {
        flags |= mf::SHORTDEPTHRANGE;
    }
    if !t.backgroundshaderpass.is_null() {
        flags |= mf::VERTEXTEXTUREBLEND;
    }
    const THROUGH: c_int = mf::REFRACTION | mf::WATERSHADER | mf::CAMERA;
    if flags & mf::BLENDED == 0 {
        flags &= !THROUGH;
    } else if flags & THROUGH != 0 {
        flags &= !mf::BLENDED;
    }
    if *env.allowalphatocoverage && *env.r_transparent_alphatocoverage >= 2 && flags & (mf::BLENDED | mf::ALPHA | mf::ADD | mf::CUSTOMBLEND) == mf::BLENDED | mf::ALPHA {
        // promote alphablend to alphatocoverage (a type of alphatest) if antialiasing is on
        flags = flags & !(mf::BLENDED | mf::ALPHA) | mf::ALPHATEST;
    }
    if flags & (mf::BLENDED | mf::NODEPTHTEST) == mf::BLENDED && *env.r_transparentdepthmasking != 0 && t.basematerialflags & mf::BLENDED == 0 {
        flags |= mf::TRANSDEPTH;
    }
    flags
}

/// runs the tcmods of a shader pass on a texture matrix
unsafe fn tcmods(env: &Env, rs: &RSurface, matrix: *mut matrix4x4_t, tcmods: &[q3shaderinfo_layer_tcmod_t], flags: c_int) {
    const IDENTITY: Matrix4x4 = Matrix4x4 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] };
    for tcmod in tcmods {
        if *(addr_of!(tcmod.tcmod) as *const c_int) == 0 {
            break;
        }
        let base = if flags & mf::WATERSCROLL != 0 { env.waterscrollmatrix } else { &IDENTITY };
        xrs_rsurf_tcmod(&rs.s, matrix as *mut Matrix4x4, tcmod, base);
    }
}

/// The rest of `R_GetCurrentTexture`, for a texture that isn't up to date.
///
/// # Safety
/// `env` as the engine sets it up, an entity with a model is active, `t` is one of the model's textures (or like one).
#[no_mangle]
pub unsafe extern "C" fn xrs_material_update_texture(env: *const Env, base: *mut texture_t) -> *mut texture_t {
    let env = &*env;
    let rs = &*env.rsurface;
    let ent = &*rs.entity;
    (*base).update_lastrenderframe = *env.textureframe;
    (*base).update_lastrenderentity = rs.entity as *mut c_void;
    (*base).camera_entity = if ent.entitynumber >= 32768 && ent.entitynumber < 2 * 32768 { ent.entitynumber } else { 0 };
    let t = animated(rs, base);
    (*base).currentframe = t;
    // only the engine's callbacks below run while this is borrowed, and they don't touch textures (texture_t)
    let t = &mut *t;
    let time = rs.s.shadertime;

    // update currentskinframe to be a qw skin or animation frame
    if rs.s.ent_qwskin >= 0 {
        t.currentskinframe = (env.qwskin_frame)(rs.s.ent_qwskin);
        if !t.materialshaderpass.is_null() && t.currentskinframe.is_null() {
            t.currentskinframe = pass_frame(&*t.materialshaderpass, time);
        }
    } else if !t.materialshaderpass.is_null() && (*t.materialshaderpass).numframes >= 2 {
        t.currentskinframe = pass_frame(&*t.materialshaderpass, time);
    }
    if !t.backgroundshaderpass.is_null() && (*t.backgroundshaderpass).numframes >= 2 {
        t.backgroundcurrentskinframe = pass_frame(&*t.backgroundshaderpass, time);
    }

    let mut flags = t.basematerialflags;
    let mut alpha = ent.alpha * t.basealpha;
    if flags & mf::WATERALPHA != 0 && ((*ent.model).brush.supportwateralpha || *env.r_water != 0 || *env.r_novis != 0 || *env.r_trippy != 0) {
        alpha *= *env.r_wateralpha;
    }
    t.currentalpha = alpha;
    if !(*env.water).enabled || *env.isoverlay {
        flags &= !(mf::WATERSHADER | mf::REFRACTION | mf::REFLECTION | mf::CAMERA);
    } else if flags & mf::WATERSHADER != 0 {
        flags |= mf::ALPHA | mf::BLENDED | mf::NOSHADOW; // we apply wateralpha later
    }
    let mut colors = lighting(env, rs, t, &mut flags);
    t.render_colormap_pants = ent.colormap_pantscolor;
    t.render_colormap_shirt = ent.colormap_shirtcolor;
    flags = blending(env, rs, t, alpha, flags);

    // there is no tcmod
    if flags & mf::WATERSCROLL != 0 {
        *(addr_of_mut!(t.currenttexmatrix) as *mut Matrix4x4) = *env.waterscrollmatrix;
        *(addr_of_mut!(t.currentbackgroundtexmatrix) as *mut Matrix4x4) = *env.waterscrollmatrix;
    } else if flags & mf::CUSTOMSURFACE == 0 {
        let identity = Matrix4x4 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] };
        *(addr_of_mut!(t.currenttexmatrix) as *mut Matrix4x4) = identity;
        *(addr_of_mut!(t.currentbackgroundtexmatrix) as *mut Matrix4x4) = identity;
    }
    if !t.materialshaderpass.is_null() {
        tcmods(env, rs, &mut t.currenttexmatrix, &(*t.materialshaderpass).tcmods, flags);
    }

    let length2 = |v: &[f32; 3]| v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    let colormapping = length2(&t.render_colormap_pants) + length2(&t.render_colormap_shirt) >= 1.0 / 1048576.0;
    t.colormapping = colormapping;
    if !(*t.currentskinframe).qpixels.is_null() {
        (env.generatetextures)(t.currentskinframe, colormapping);
    }
    let or = |a: *mut rtexture_t, b| if a.is_null() { b } else { a };
    let base_of = |s: &skinframe_s| if !colormapping && !s.merged.is_null() { s.merged } else { s.base };
    let (white, black, blanknormalmap) = (*env.r_texture_white, *env.r_texture_black, *env.r_texture_blanknormalmap);
    let skin = &*t.currentskinframe;
    t.basetexture = or(base_of(skin), *env.r_texture_notexture);
    t.pantstexture = if colormapping { skin.pants } else { null_mut() };
    t.shirttexture = if colormapping { skin.shirt } else { null_mut() };
    t.nmaptexture = or(skin.nmap, blanknormalmap);
    t.glosstexture = black;
    t.glowtexture = skin.glow;
    t.fogtexture = skin.fog;
    t.reflectmasktexture = skin.reflect;
    t.backgroundglosstexture = black;
    if !t.backgroundshaderpass.is_null() {
        tcmods(env, rs, &mut t.currentbackgroundtexmatrix, &(*t.backgroundshaderpass).tcmods, flags);
        let skin = &*t.backgroundcurrentskinframe;
        t.backgroundbasetexture = base_of(skin);
        t.backgroundnmaptexture = or(skin.nmap, blanknormalmap);
        t.backgroundglowtexture = skin.glow;
        // make sure that if glow is going to be used, both textures are not NULL
        if t.backgroundglowtexture.is_null() && !t.glowtexture.is_null() {
            t.backgroundglowtexture = black;
        }
        if t.glowtexture.is_null() && !t.backgroundglowtexture.is_null() {
            t.glowtexture = black;
        }
    } else {
        t.backgroundbasetexture = white;
        t.backgroundnmaptexture = blanknormalmap;
        t.backgroundglowtexture = null_mut();
    }

    let mut specularscale = 0.0f32;
    let mut specularpower = *env.r_shadow_glossexponent;
    // TODO: store reference values for these in the texture?
    if *env.r_shadow_gloss > 0 {
        let gloss = skin.gloss;
        let background = if t.backgroundcurrentskinframe.is_null() { null_mut() } else { (*t.backgroundcurrentskinframe).gloss };
        if !gloss.is_null() || !background.is_null() {
            if *env.r_shadow_glossintensity > 0.0 {
                t.glosstexture = or(gloss, white);
                t.backgroundglosstexture = or(background, white);
                specularscale = *env.r_shadow_glossintensity;
            }
        } else if *env.r_shadow_gloss >= 2 && *env.r_shadow_gloss2intensity > 0.0 {
            t.glosstexture = white;
            t.backgroundglosstexture = white;
            specularscale = *env.r_shadow_gloss2intensity;
            specularpower = *env.r_shadow_gloss2exponent;
        }
    }
    specularscale *= t.specularscalemod;
    t.specularpower = specularpower * t.specularpowermod;

    // lightmaps mode looks bad with dlights using actual texturing, so turn
    // off the colormap and glossmap, but leave the normalmap on as it still
    // accurately represents the shading involved
    let lightmaps = *env.gl_lightmaps;
    if lightmaps != 0 && rs.entity as *const _ != env.ui_entity {
        t.basetexture = *env.r_texture_grey128;
        t.pantstexture = black;
        t.shirttexture = black;
        t.glosstexture = black;
        t.glowtexture = null_mut();
        t.fogtexture = null_mut();
        t.reflectmasktexture = null_mut();
        t.backgroundbasetexture = null_mut();
        t.backgroundglosstexture = black;
        t.backgroundglowtexture = null_mut();
        if lightmaps < 2 {
            t.nmaptexture = blanknormalmap;
            t.backgroundnmaptexture = blanknormalmap;
        }
        specularscale = 0.0;
        flags = mf::WALL | flags & (mf::NOCULLFACE | mf::MODELLIGHT | mf::NODEPTHTEST | mf::SHORTDEPTHRANGE);
    }

    if specularscale != 1.0 {
        for c in [&mut colors.modellight_specular, &mut colors.lightmap_specular, &mut colors.rtlight_specular] {
            *c = c.map(|c| c * specularscale);
        }
    }
    colors.store(t);
    t.currentmaterialflags = flags;
    t.currentblendfunc = if flags & mf::ADD != 0 {
        [gl::SRC_ALPHA, gl::ONE]
    } else if flags & mf::ALPHA != 0 {
        [gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA]
    } else if flags & mf::CUSTOMBLEND != 0 {
        t.customblendfunc
    } else {
        [gl::ONE, gl::ZERO]
    };
    t
}

/// `R_GetCurrentTexture`
///
/// # Safety
/// As `xrs_material_update_texture`
#[inline(always)]
pub unsafe fn current(env: &Env, t: *mut texture_t) -> *mut texture_t {
    let rs = env.rsurface;
    if (*t).update_lastrenderframe == *env.textureframe && (*t).update_lastrenderentity == (*rs).entity as *mut c_void && !(*rs).s.forcecurrenttextureupdate {
        return (*t).currentframe;
    }
    xrs_material_update_texture(env, t)
}
