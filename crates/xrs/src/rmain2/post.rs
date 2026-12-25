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

//! What happens to the image between rendering the scene and showing it: resolution, bloom, motion blur, and the
//! final copy with color correction.

use super::env::{bound, count, int, stat, textype, value, Env, Target};
use super::program::{bind, select};
use super::view::{target, texcoords, Kind};
use crate::material::env::{gl, slot, unit};
use crate::material::uniforms::Uniforms;
use crate::matrix::Matrix4x4;
use crate::msg::write::c_int_f64;
use crate::particles::random::between;
use crate::shadow::length;
use crate::sys::rtexture_t;
use crate::v4::c_int as c_int_f32;
use core::ffi::{c_int, c_uint};
use core::mem::MaybeUninit;
use core::ptr::{null, null_mut};

const MODE_POSTPROCESS: c_uint = 1;
// SHADERPERMUTATION_*
const VIEWTINT: u32 = 1 << 2;
const SATURATION: u32 = 1 << 4;
const GAMMARAMPS: u32 = 1 << 9;
const BLOOM: u32 = 1 << 12;
const POSTPROCESSING: u32 = 1 << 14;
/// `RENDERPATH_GL32`
const GL32: c_int = 0;
const GL_COLOR_BUFFER_BIT: c_int = 0x4000;

/// a quad over the whole viewport
unsafe fn draw_quad(env: &Env) {
    (env.drawelements)(0, 4, 0, 2, env.quad3i, null(), 0, env.quad3s, null(), 0);
}

/// how large the scene is rendered, from r_viewscale and, to reach a frame rate, the time of the last frame
unsafe fn viewscale(env: &Env) -> f64 {
    let fps = &mut *env.viewscalefps;
    if int(env.r_viewscale_fpsscaling) != 0 {
        let targettime = 1.0 / value(env.r_viewscale_fpsscaling_target) as f64;
        let stepmax = value(env.r_viewscale_fpsscaling_stepmax);
        let mut adjust = (targettime - *env.lastdrawscreentime) * value(env.r_viewscale_fpsscaling_multiply) as f64;
        adjust = bound(-stepmax as f64, adjust, stepmax as f64);
        let step = value(env.r_viewscale_fpsscaling_stepsize);
        if step > 0.0 {
            let steps = adjust / step as f64;
            adjust = if adjust > 0.0 { steps.floor() } else { steps.ceil() } * step as f64;
        }
        *fps = bound(value(env.r_viewscale_fpsscaling_min), (*fps as f64 + adjust) as f32, 1.0);
    } else {
        *fps = 1.0;
    }
    let mut scale = value(env.r_viewscale) as f64 * (*fps as f64).sqrt();
    if *env.samples != 0 {
        // supersampling
        scale *= (*env.samples as f64).sqrt();
    }
    bound(0.03125, scale, 4.0)
}

/// `R_Bloom_StartFrame`: the sizes of the textures of this frame, and the one to render to
///
/// # Safety
/// `env` as the engine sets it up, this goes for all functions here.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_startbloom(env: *const Env) {
    let env = &*env;
    let fb = &mut *env.fb;
    let view = &mut *env.view;
    // the ones of the last frame
    fb.screen = null_mut();
    fb.bloom = null_mut();
    let mut color = textype::COLORBUFFER;
    fb.usedepthtextures = false;
    if *env.renderpath == GL32 {
        fb.usedepthtextures = int(env.r_usedepthtextures) != 0;
        match int(env.r_viewfbo) {
            2 => color = textype::COLORBUFFER16F,
            3 => color = textype::COLORBUFFER32F,
            _ => {}
        }
    }

    let scale = viewscale(env);
    let max = *env.maxtexturesize as c_int;
    let size = |n: c_int| bound(1, c_int_f64((n as f64 * scale).ceil()), max);
    let (width, height) = (size(view.width), size(view.height));

    // bloom often has a lower resolution, which is faster
    fb.bloomheight = c_int_f32(bound(1.0, value(env.r_bloom_resolution) * 0.75, height as f32));
    fb.bloomwidth = bound(1, fb.bloomheight.wrapping_mul(width).wrapping_div(height), width);
    fb.bloomwidth = bound(1, fb.bloomwidth, max);
    fb.bloomheight = bound(1, fb.bloomheight, max);

    let blur = || value(env.r_motionblur) > 0.0 || value(env.r_damageblur) > 0.0;
    if int(env.r_bloom) != 0 || (!(env.stereo)() && blur()) {
        let radius = value(env.r_bloom_blur);
        if int(env.r_bloom_resolution) < 4 || radius < 1.0 || radius >= 512.0 || view.width > max || view.height > max {
            (env.setcvar)(env.r_bloom, 0.0);
            (env.setcvar)(env.r_motionblur, 0.0);
            (env.setcvar)(env.r_damageblur, 0.0);
        }
    }
    if int(env.r_bloom) == 0 {
        fb.bloomwidth = 0;
        fb.bloomheight = 0;
    }

    // The texture for motion blur is the only one that lasts longer than a frame, and only the main view has it
    if view.ismain && (fb.width != width || fb.height != height || fb.textype != color) {
        if !fb.ghost.is_null() {
            (env.freetexture)(fb.ghost);
        }
        fb.ghost = null_mut();
        fb.width = width;
        fb.height = height;
        fb.textype = color;
        if width != 0 && height != 0 {
            if blur() {
                fb.ghost = (env.makeghost)(width, height, color);
            }
            fb.ghost_valid = false;
        }
    }
    let kind = Kind { size: [width, height], depth: textype::DEPTHBUFFER24STENCIL8, color: [color, textype::UNUSED, textype::UNUSED, textype::UNUSED] };
    fb.screen = target(env, kind, true);
    view.clear = true;
}

/// `R_Bloom_MakeTexture`: a small, blurred copy of the scene
unsafe fn make_bloom(env: &Env) {
    let fb = &mut *env.fb;
    let material = &*env.material;
    let (width, height) = (fb.bloomwidth, fb.bloomheight);
    let pixels = width.wrapping_mul(height);
    let generic = |t: *mut Target, suppresstexalpha: bool| super::program::xrs_program_generic(env.program, (*t).colortexture[0], false, true, suppresstexalpha);
    let kind = Kind { size: [width, height], depth: textype::UNUSED, color: [(*fb.screen).colortextype[0], textype::UNUSED, textype::UNUSED, textype::UNUSED] };
    let next = || {
        let t = target(env, kind, false);
        (env.settargets)((*t).fbo);
        t
    };
    count(env, stat::BLOOM, 1);

    // scale the scene down
    let mut viewport = MaybeUninit::uninit();
    (env.ortho)(viewport.as_mut_ptr(), &Matrix4x4::IDENTITY, 0, 0, width, height, 0.0, 0.0, 1.0, 1.0, -10.0, 100.0, null());
    let mut prev = fb.screen;
    let mut cur = next();
    (env.setviewport)(viewport.as_ptr());
    (material.cullface)(gl::NONE);
    (material.depthtest)(0);
    (material.blendfunc)(gl::ONE, gl::ZERO);
    let c = value(env.r_bloom_colorscale);
    (env.color)(c, c, c, 1.0);
    (env.arrays_generic)(4, env.screenvertex3f, null(), (*prev).texcoord2f.as_ptr());
    generic(prev, true);
    draw_quad(env);
    count(env, stat::BLOOM_DRAWPIXELS, pixels);

    // multiply it with itself as often as wanted, to darken it
    let exponent = value(env.r_bloom_colorexponent);
    let end = if exponent < 32.0 { exponent } else { 32.0 };
    let mut x = 1;
    while (x as f32) < end {
        prev = cur;
        cur = next();
        x *= 2;
        if x <= 2 {
            (env.clear)(GL_COLOR_BUFFER_BIT, null(), 1.0, 0);
        }
        (material.blendfunc)(gl::SRC_COLOR, gl::ZERO);
        (env.color)(1.0, 1.0, 1.0, 1.0);
        (env.arrays_generic)(4, env.screenvertex3f, null(), (*prev).texcoord2f.as_ptr());
        generic(prev, false);
        draw_quad(env);
        count(env, stat::BLOOM_DRAWPIXELS, pixels);
    }

    // blur it, first vertically, then horizontally: copies with different offsets on top of each other
    let range = int(env.r_bloom_blur).wrapping_mul(width) / 320;
    let mut brighten = (value(env.r_bloom_brighten) as f64).sqrt() as f32;
    if range >= 1 {
        // for what the weights below lose
        brighten *= (3 * range / (2 * range - 1)) as f32;
    }
    for vertical in [true, false] {
        prev = cur;
        cur = next();
        (material.blendfunc)(gl::ONE, gl::ZERO);
        generic(prev, false);
        let (w, h) = ((*prev).width as f32, (*prev).height as f32);
        for x in range.wrapping_neg()..=range {
            let (dx, dy) = if vertical { (0.0 / w, x as f32 / h) } else { (x as f32 / w, 0.0 / h) };
            for (to, from) in fb.offsettexcoord2f.as_chunks_mut::<2>().0.iter_mut().zip((*prev).texcoord2f.as_chunks::<2>().0) {
                *to = [dx + from[0], dy + from[1]];
            }
            // like a 'dot' particle, fading sharply to black at the edges
            let mut r = brighten / (range * 2 + 1) as f32;
            if range >= 1 {
                r *= 1.0 - (x * x) as f32 / ((range + 1) * (range + 1)) as f32;
            }
            if r <= 0.0 {
                continue;
            }
            (env.color)(r, r, r, 1.0);
            (env.arrays_generic)(4, env.screenvertex3f, null(), fb.offsettexcoord2f.as_ptr());
            draw_quad(env);
            count(env, stat::BLOOM_DRAWPIXELS, pixels);
            (material.blendfunc)(gl::ONE, gl::ONE);
        }
    }
    fb.bloom = cur;
}

/// whether the final copy does something to the colors; the order of the tests is the C's
unsafe fn saturation(env: &Env) -> bool {
    !(env.stereomasking)() && value(env.r_glsl_saturation) != 1.0
}

/// `R_BlendView_IsTrivial`: whether the final copy would change nothing, so that the scene can be rendered where it
/// has to be in the end
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_blendistrivial(env: *const Env, viewwidth: c_int, viewheight: c_int, width: c_int, height: c_int) -> bool {
    let env = &*env;
    viewwidth == width
        && viewheight == height
        && int(env.r_viewfbo) == 0
        && (*env.fb).bloomwidth == 0
        && !((*env.viewblend)[3] > 0.0)
        && *(*env.program).trivialgamma
        && int(env.r_glsl_postprocess) == 0
        && !saturation(env)
        // these change how the shader is compiled
        && int(env.r_fxaa) == 0
        && value(env.r_colorfringe) == 0.0
}

/// how strong the blur is, from the speed of the player, the mouse and the damage taken
unsafe fn blur_alpha(env: &Env) -> f32 {
    let blur = &mut *env.blur;
    let max = |a: f64, b: f64| if a > b { a } else { b };
    // how far a speed is between two limits
    let part = |speed: f64, min: f32, top: f32| {
        let range = top - min;
        bound(0.0, (speed - min as f64) / (if 1.0 > range { 1.0 } else { range }) as f64, 1.0) as f32
    };
    let velocity = part(length(&*env.movement_velocity), value(env.r_motionblur_velocityfactor_minspeed), value(env.r_motionblur_velocityfactor_maxspeed));
    let turned = (length(&*env.viewangles) - length(&blur.oldangles)).abs() * 10.0;
    let mouse = part(turned, value(env.r_motionblur_mousefactor_minspeed), value(env.r_motionblur_mousefactor_maxspeed));
    let factor = velocity * value(env.r_motionblur_velocityfactor) + mouse * value(env.r_motionblur_mousefactor);

    let frametime = *env.time - *env.oldtime;
    let new = bound(0.0, frametime / max(0.001, value(env.r_motionblur_averaging) as f64), 1.0) as f32;
    blur.average = blur.average * (1.0 - new) + factor * new;
    let minblur = value(env.r_motionblur_minblur);
    let factor = blur.average * (1.0 - minblur) + minblur;

    // the same for all frame rates
    let strength = value(env.r_motionblur) * factor / 80.0 + value(env.r_damageblur) * (*env.damage / 1600.0);
    let alpha = (1.0 - (-strength as f64 / max(0.0001, frametime)).exp()) as f32;
    // a bit of randomness against ghosts that never fade
    let randomize = value(env.r_motionblur_randomize);
    let alpha = (alpha as f64 * between(1.0 - randomize, 1.0 + randomize)) as f32;
    bound(0.0, alpha, value(env.r_motionblur_maxblur))
}

/// `R_MotionBlurView`: blends the last frame over this one, and keeps the result for the next
///
/// # Safety
/// As above, the textures are those of `fbo`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_frame_motionblur(env: *const Env, fbo: c_int, depth: *mut rtexture_t, color: *mut rtexture_t, x: c_int, y: c_int, width: c_int, height: c_int) {
    let env = &*env;
    let fb = &mut *env.fb;
    (env.entitymatrix)(&Matrix4x4::IDENTITY);
    let wanted = || value(env.r_motionblur) > 0.0 || (value(env.r_damageblur) > 0.0 && *env.damage != 0.0);
    if !(*env.view).ismain || (env.stereo)() || !wanted() || fb.ghost.is_null() {
        return;
    }
    let alpha = blur_alpha(env);
    *env.motionbluralpha = alpha;
    (env.reset2d)(fbo, depth, color, x, y, width, height);
    if alpha > 0.0 && !*env.envmap && fb.ghost_valid {
        ((*env.material).blendfunc)(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        (env.color)(1.0, 1.0, 1.0, alpha);
        let (w, h) = (width as f32, height as f32);
        fb.ghosttexcoord2f = texcoords(0.0, 0.0, w, h, w, h);
        (env.arrays_generic)(4, env.screenvertex3f, null(), fb.ghosttexcoord2f.as_ptr());
        super::program::xrs_program_generic(env.program, fb.ghost, false, true, true);
        draw_quad(env);
        count(env, stat::BLOOM_DRAWPIXELS, width.wrapping_mul(height));
    }
    (*env.blur).oldangles = *env.viewangles;
    (env.copytotexture)(fb.ghost, 0, 0, x, y, width, height);
    count(env, stat::BLOOM_COPYPIXELS, width.wrapping_mul(height));
    fb.ghost_valid = true;
}

/// `R_BlendView`: the final copy, with bloom, view tint, gamma and so on
///
/// # Safety
/// As above, `depth` and `color` are those of `fbo`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_frame_blend(env: *const Env, viewcolor: *mut rtexture_t, fbo: c_int, depth: *mut rtexture_t, color: *mut rtexture_t, x: c_int, y: c_int, width: c_int, height: c_int) {
    let env = &*env;
    let fb = &mut *env.fb;
    (env.entitymatrix)(&Matrix4x4::IDENTITY);
    if fb.bloomwidth != 0 {
        make_bloom(env);
    }
    let mut uservecs = [[0.0f32; 4]; 4];
    (env.uservecs)(uservecs.as_mut_ptr());

    (env.reset2d)(fbo, depth, color, x, y, width, height);
    (env.color)(1.0, 1.0, 1.0, 1.0);
    ((*env.material).blendfunc)(gl::ONE, gl::ZERO);

    let mut viewtexture = viewcolor;
    let mut bloom = fb.bloom.as_ref().map_or(null_mut(), |b| b.colortexture[0]);
    let debug = int(env.r_rendertarget_debug);
    if debug >= 0 {
        if let Some(t) = crate::shadow::record::<Target>(&fb.rendertargets, debug as usize) {
            if !(*t).colortexture[0].is_null() {
                viewtexture = (*t).colortexture[0];
                bloom = null_mut();
            }
        }
    }
    let bloomtexcoords = if bloom.is_null() { null() } else { (*fb.bloom).texcoord2f.as_ptr() };
    (env.arrays_mesh)(4, env.screenvertex3f, null(), null(), null(), null(), (*fb.screen).texcoord2f.as_ptr(), bloomtexcoords);

    let program = &*env.program;
    let tint = *env.viewblend;
    let feature = |on: bool, bit: u32| if on { bit } else { 0 };
    let permutation = feature(fb.bloomwidth != 0, BLOOM)
        | feature(tint[3] > 0.0, VIEWTINT)
        | feature(!*program.trivialgamma, GAMMARAMPS)
        | feature(int(env.r_glsl_postprocess) != 0, POSTPROCESSING)
        | feature(saturation(env), SATURATION);
    select(program, MODE_POSTPROCESS, permutation as u64);
    bind(program, unit::FIRST, viewtexture);
    bind(program, unit::SECOND, bloom);
    bind(program, unit::GAMMA_RAMPS, *(*env.material).r_texture_gammaramps);
    let uniforms = Uniforms::current(&*env.material);
    let (w, h) = (fb.width, fb.height);
    uniforms.put(slot::VIEW_TINT_COLOR, || tint);
    uniforms.put(slot::PIXEL_SIZE, || [(1.0 / w as f64) as f32, (1.0 / h as f64) as f32]);
    for (slot, v) in [slot::USER_VEC1, slot::USER_VEC2, slot::USER_VEC3, slot::USER_VEC4].into_iter().zip(uservecs) {
        uniforms.put(slot, || v);
    }
    uniforms.put(slot::SATURATION, || [value(env.r_glsl_saturation)]);
    uniforms.put(slot::PIXEL_TO_SCREEN_TEX_COORD, || [1.0 / w as f32, 1.0 / h as f32]);
    uniforms.put(slot::BLOOM_COLOR_SUBTRACT, || {
        let c = value(env.r_bloom_colorsubtract);
        [c, c, c, 0.0]
    });
    uniforms.put(slot::COLOR_FRINGE, || [value(env.r_colorfringe)]);
    draw_quad(env);
    count(env, stat::BLOOM_DRAWPIXELS, (*env.view).view.width.wrapping_mul((*env.view).view.height));
}
