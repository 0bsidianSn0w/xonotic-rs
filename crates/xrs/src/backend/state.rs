// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_backend.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Raster state: blending, depth, culling, scissor, viewport and so on. Each setter compares with what GL has and
//! calls it only for a change; the engine's C has the same comparison in front of the hot ones, to save the call.

use core::ffi::c_int;

use super::gl::*;
use crate::glstate::{GlState, COLOR, POSITION};

/// `xrs_glraster_t`: what was set in GL last, and what the engine asked for where that differs
#[repr(C)]
pub struct Raster {
    cullface: c_int,
    cullfaceenable: c_int,
    /// what the engine asked for
    blendfunc: [c_int; 2],
    /// what GL has: it matters only while blending is on, so it is only set then
    glblendfunc: [c_int; 2],
    /// 0: not known
    blendequation: c_int,
    /// red 1, green 2, blue 4, alpha 8
    colormask: c_int,
    depthtest: c_int,
    depthfunc: c_int,
    scissortest: c_int,
    depthrange: [f32; 2],
    polygonoffset: [f32; 2],
    blend: bool,
    depthmask: u8,
    alphatocoverage: bool,
    viewportknown: bool,
    viewport: [c_int; 4],
    scissor: [c_int; 4],
    scissorknown: bool,
    // the bits of the values that glClear uses, as NaN is unequal to itself
    clearcolorknown: bool,
    cleardepthknown: bool,
    clearstencilknown: bool,
    clearcolor: [u32; 4],
    cleardepth: u32,
    clearstencil: c_int,
    pub(super) uniformbufferobject: c_int,
    pub(super) framebufferobject: c_int,
    /// some platforms have one that is not 0
    pub(super) defaultframebufferobject: c_int,
}

const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Raster>() == 136);
    assert!(offset_of!(Raster, blend) == 60 && offset_of!(Raster, viewport) == 64 && offset_of!(Raster, scissorknown) == 96);
};

impl GlState {
    unsafe fn capability(&self, cap: u32, on: bool) {
        (if on { self.fns.enable } else { self.fns.disable })(cap);
    }
}

/// GL_Backend_ResetState: brings GL and what is remembered of it to the same defaults.
///
/// # Safety
/// The context is current; `gl` is zeroed but for its functions, `env` and the default framebuffer.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_resetstate(gl: *mut GlState) {
    let gl = &mut *gl;
    let r = &mut gl.raster;
    r.depthtest = 1;
    r.alphatocoverage = false;
    r.blendfunc = [GL_ONE as c_int, GL_ZERO as c_int];
    r.glblendfunc = r.blendfunc;
    r.blend = false;
    r.depthmask = 1;
    r.colormask = 15;
    r.cullface = GL_FRONT as c_int;
    r.cullfaceenable = 0;
    r.polygonoffset = [0.0; 2];
    r.framebufferobject = 0;
    r.depthfunc = GL_LEQUAL as c_int;
    gl.color4f = [1.0; 4];
    let f = &gl.fns;
    (f.color_mask)(1, 1, 1, 1);
    (f.blend_func)(GL_ONE, GL_ZERO);
    (f.disable)(GL_BLEND);
    (f.cull_face)(GL_FRONT);
    (f.disable)(GL_CULL_FACE);
    (f.depth_func)(GL_LEQUAL);
    (f.enable)(GL_DEPTH_TEST);
    (f.depth_mask)(1);
    (f.polygon_offset)(0.0, 0.0);
    (gl.bind_buffer)(GL_ARRAY_BUFFER, 0);
    (gl.bind_buffer)(GL_ELEMENT_ARRAY_BUFFER, 0);
    (f.bind_framebuffer)(GL_FRAMEBUFFER, gl.raster.defaultframebufferobject as u32);
    (gl.enable_vertex_attrib_array)(POSITION as u32);
    (gl.disable_vertex_attrib_array)(COLOR as u32);
    (gl.vertex_attrib_4f)(COLOR as u32, 1.0, 1.0, 1.0, 1.0);
    // none, so that the first use selects one
    gl.unit = crate::glstate::MAX_TEXTUREUNITS as u32;
}

/// GL_BlendFunc
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_blendfunc(gl: *mut GlState, src: c_int, dst: c_int) {
    let gl = &mut *gl;
    let r = &mut gl.raster;
    let enable = src != GL_ONE as c_int || dst != GL_ZERO as c_int;
    r.blendfunc = [src, dst];
    if enable && r.glblendfunc != [src, dst] {
        r.glblendfunc = [src, dst];
        match gl.fns.blend_func_separate {
            // ELUAN: Adreno 225 (and others) compositing workaround
            Some(separate) => separate(src as u32, dst as u32, GL_ZERO, GL_ONE),
            None => (gl.fns.blend_func)(src as u32, dst as u32),
        }
    }
    if r.blend != enable {
        r.blend = enable;
        gl.capability(GL_BLEND, enable);
    }
}

/// GL_BlendEquationSubtract
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_blendequation(gl: *mut GlState, subtract: bool) {
    let gl = &mut *gl;
    let equation = if subtract { GL_FUNC_REVERSE_SUBTRACT } else { GL_FUNC_ADD };
    if gl.raster.blendequation != equation as c_int {
        gl.raster.blendequation = equation as c_int;
        (gl.fns.blend_equation)(equation);
    }
}

/// GL_DepthMask
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_depthmask(gl: *mut GlState, state: c_int) {
    let gl = &mut *gl;
    if c_int::from(gl.raster.depthmask) != state {
        gl.raster.depthmask = state as u8;
        (gl.fns.depth_mask)(state as u8);
    }
}

/// GL_DepthTest
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_depthtest(gl: *mut GlState, state: c_int) {
    let gl = &mut *gl;
    if gl.raster.depthtest != state {
        gl.raster.depthtest = state;
        gl.capability(GL_DEPTH_TEST, state != 0);
    }
}

/// GL_DepthFunc
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_depthfunc(gl: *mut GlState, state: c_int) {
    let gl = &mut *gl;
    if gl.raster.depthfunc != state {
        gl.raster.depthfunc = state;
        (gl.fns.depth_func)(state as u32);
    }
}

/// GL_DepthRange
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_depthrange(gl: *mut GlState, near: f32, far: f32) {
    let gl = &mut *gl;
    if gl.raster.depthrange != [near, far] {
        gl.raster.depthrange = [near, far];
        (gl.fns.depth_range)(near as f64, far as f64);
    }
}

/// GL_PolygonOffset
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_polygonoffset(gl: *mut GlState, planeoffset: f32, depthoffset: f32) {
    let gl = &mut *gl;
    if gl.raster.polygonoffset != [planeoffset, depthoffset] {
        gl.raster.polygonoffset = [planeoffset, depthoffset];
        (gl.fns.polygon_offset)(planeoffset, depthoffset);
    }
}

/// R_SetStencil
///
/// # Safety
/// The backend is started.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_gl_stencil(gl: *mut GlState, enable: bool, writemask: c_int, fail: c_int, zfail: c_int, zpass: c_int, compare: c_int, reference: c_int, mask: c_int) {
    let gl = &*gl;
    gl.capability(GL_STENCIL_TEST, enable);
    (gl.fns.stencil_mask)(writemask as u32);
    (gl.fns.stencil_op)(fail as u32, zfail as u32, zpass as u32);
    (gl.fns.stencil_func)(compare as u32, reference, mask as u32);
}

fn other_face(face: c_int) -> c_int {
    match face as u32 {
        GL_FRONT => GL_BACK as c_int,
        GL_BACK => GL_FRONT as c_int,
        _ => face,
    }
}

/// GL_SetMirrorState when the state has changed: the culled face is the other one.
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_mirror(gl: *mut GlState) {
    let gl = &mut *gl;
    let face = other_face(gl.raster.cullface);
    if face != gl.raster.cullface {
        gl.raster.cullface = face;
        (gl.fns.cull_face)(face as u32);
    }
}

/// GL_CullFace: GL_NONE turns culling off.
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_cullface(gl: *mut GlState, state: c_int, mirrored: bool) {
    let gl = &mut *gl;
    let state = if mirrored { other_face(state) } else { state };
    let enable = state != GL_NONE as c_int;
    if (gl.raster.cullfaceenable != 0) != enable {
        gl.raster.cullfaceenable = enable as c_int;
        gl.capability(GL_CULL_FACE, enable);
    }
    if enable && gl.raster.cullface != state {
        gl.raster.cullface = state;
        (gl.fns.cull_face)(state as u32);
    }
}

/// GL_AlphaToCoverage: turns the alpha value of the pixel into 0%, 25%, 50%, 75% or 100% by masking the multisample
/// fragments accordingly
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_alphatocoverage(gl: *mut GlState, state: bool) {
    let gl = &mut *gl;
    if gl.raster.alphatocoverage != state {
        gl.raster.alphatocoverage = state;
        gl.capability(GL_SAMPLE_ALPHA_TO_COVERAGE, state);
    }
}

/// GL_ColorMask with the bits of `Raster::colormask`
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_colormask(gl: *mut GlState, state: c_int) {
    let gl = &mut *gl;
    if gl.raster.colormask != state {
        gl.raster.colormask = state;
        let bit = |i: u32| (state >> i & 1) as u8;
        (gl.fns.color_mask)(bit(0), bit(1), bit(2), bit(3));
    }
}

/// GL_Color. GL doesn't use it while the color array is on, and it's set again when the array is turned off.
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_color(gl: *mut GlState, r: f32, g: f32, b: f32, a: f32) {
    let gl = &mut *gl;
    gl.color4f = [r, g, b, a];
    if gl.arraysenabled & 1 << COLOR == 0 {
        (gl.vertex_attrib_4f)(COLOR as u32, r, g, b, a);
    }
}

/// The GL part of R_SetViewport
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_viewport(gl: *mut GlState, x: c_int, y: c_int, width: c_int, height: c_int) {
    let gl = &mut *gl;
    let r = &mut gl.raster;
    if !r.viewportknown || r.viewport != [x, y, width, height] {
        r.viewportknown = true;
        r.viewport = [x, y, width, height];
        (gl.fns.viewport)(x, y, width, height);
    }
}

/// GL_Scissor
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_scissor(gl: *mut GlState, x: c_int, y: c_int, width: c_int, height: c_int) {
    let gl = &mut *gl;
    let r = &mut gl.raster;
    if !r.scissorknown || r.scissor != [x, y, width, height] {
        r.scissorknown = true;
        r.scissor = [x, y, width, height];
        (gl.fns.scissor)(x, y, width, height);
    }
}

/// GL_ScissorTest
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_scissortest(gl: *mut GlState, state: c_int) {
    let gl = &mut *gl;
    if gl.raster.scissortest != state {
        gl.raster.scissortest = state;
        gl.capability(GL_SCISSOR_TEST, state != 0);
    }
}

/// GL_Clear. Without a color it is opaque black; for transparent black one has to be given. `stencil` is false if
/// there is no stencil buffer, as drivers warn about clearing what does not exist.
///
/// # Safety
/// The backend is started; `color` is NULL or valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_clear(gl: *mut GlState, mask: c_int, color: *const [f32; 4], depth: f32, stencilvalue: c_int, stencil: bool) {
    let gl = &mut *gl;
    let r = &mut gl.raster;
    let mask = if stencil { mask as u32 } else { mask as u32 & !GL_STENCIL_BUFFER_BIT };
    if mask & GL_COLOR_BUFFER_BIT != 0 {
        let c = color.as_ref().unwrap_or(&[0.0, 0.0, 0.0, 1.0]);
        let bits = c.map(f32::to_bits);
        if !r.clearcolorknown || r.clearcolor != bits {
            (r.clearcolorknown, r.clearcolor) = (true, bits);
            (gl.fns.clear_color)(c[0], c[1], c[2], c[3]);
        }
    }
    if mask & GL_DEPTH_BUFFER_BIT != 0 && (!r.cleardepthknown || r.cleardepth != depth.to_bits()) {
        (r.cleardepthknown, r.cleardepth) = (true, depth.to_bits());
        (gl.fns.clear_depth)(depth as f64);
    }
    if mask & GL_STENCIL_BUFFER_BIT != 0 && (!r.clearstencilknown || r.clearstencil != stencilvalue) {
        (r.clearstencilknown, r.clearstencil) = (true, stencilvalue);
        (gl.fns.clear_stencil)(stencilvalue);
    }
    (gl.fns.clear)(mask);
}
