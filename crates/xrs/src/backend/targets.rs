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

//! Framebuffer objects, reading pixels, copying to textures, and capturing video.

use core::ffi::{c_int, c_uint, c_void};
use core::ptr::null;

use super::gl::*;
use crate::glstate::{GlState, GlTexture, GL_LINEAR};

/// PBO_COUNT
const PBOS: usize = 3;

impl GlState {
    /// R_Mesh_SetRenderTargets; 0 is the screen
    pub(super) unsafe fn set_render_target(&mut self, fbo: c_int) {
        let r = &mut self.raster;
        if r.framebufferobject != fbo {
            r.framebufferobject = fbo;
            (self.fns.bind_framebuffer)(GL_FRAMEBUFFER, if fbo != 0 { fbo } else { r.defaultframebufferobject } as u32);
        }
    }

    unsafe fn attach(&self, attachment: u32, tex: &GlTexture) {
        if tex.texnum != 0 {
            (self.fns.framebuffer_texture_2d)(GL_FRAMEBUFFER, attachment, tex.gltexturetypeenum as u32, tex.texnum as u32, 0);
        }
        if tex.renderbuffernum != 0 {
            (self.fns.framebuffer_renderbuffer)(GL_FRAMEBUFFER, attachment, GL_RENDERBUFFER, tex.renderbuffernum as u32);
        }
    }
}

/// R_Mesh_SetRenderTargets
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_setrendertargets(gl: *mut GlState, fbo: c_int) {
    (*gl).set_render_target(fbo);
}

/// R_Mesh_CreateFramebufferObject; 0 if the driver doesn't take it. It is bound afterwards.
///
/// # Safety
/// The backend is started; the textures are NULL or valid, and `colors` has 4 of them.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_createfbo(gl: *mut GlState, depth: *const GlTexture, colors: *const [*const GlTexture; 4]) -> c_int {
    let gl = &mut *gl;
    let mut fbo = 0;
    (gl.fns.gen_framebuffers)(1, &mut fbo);
    gl.set_render_target(fbo as c_int);
    if let Some(depth) = depth.as_ref() {
        gl.attach(GL_DEPTH_ATTACHMENT, depth);
        if depth.glisdepthstencil {
            gl.attach(GL_STENCIL_ATTACHMENT, depth);
        }
    }
    let mut used = 0;
    for (i, color) in (*colors).iter().enumerate() {
        if let Some(color) = color.as_ref() {
            gl.attach(GL_COLOR_ATTACHMENT0 + i as u32, color);
            used = i + 1;
        }
    }
    match used {
        0 | 1 => {
            let buffer = if used == 1 { GL_COLOR_ATTACHMENT0 } else { GL_NONE };
            (gl.fns.draw_buffer)(buffer);
            (gl.fns.read_buffer)(buffer);
        }
        n => {
            const ALL: [u32; 4] = [GL_COLOR_ATTACHMENT0, GL_COLOR_ATTACHMENT0 + 1, GL_COLOR_ATTACHMENT0 + 2, GL_COLOR_ATTACHMENT0 + 3];
            (gl.fns.draw_buffers)(n as c_int, ALL.as_ptr());
            (gl.fns.read_buffer)(GL_NONE);
        }
    }
    let status = (gl.fns.check_framebuffer_status)(GL_FRAMEBUFFER);
    if status != GL_FRAMEBUFFER_COMPLETE {
        ((*gl.env).printf)(c"^1R_Mesh_CreateFramebufferObject: glCheckFramebufferStatus returned %i\n".as_ptr(), status);
        gl.raster.framebufferobject = 0; // GL unbinds it for us
        (gl.fns.delete_framebuffers)(1, &fbo);
        return 0;
    }
    fbo as c_int
}

/// R_Mesh_DestroyFramebufferObject
///
/// # Safety
/// The backend is started; `fbo` is one of its framebuffers or 0.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_destroyfbo(gl: *mut GlState, fbo: c_int) {
    let gl = &mut *gl;
    if fbo != 0 {
        // GL clears the binding if we delete something bound
        if gl.raster.framebufferobject == fbo {
            gl.raster.framebufferobject = 0;
        }
        (gl.fns.delete_framebuffers)(1, &(fbo as c_uint));
    }
}

/// GL_ReadPixelsBGRA
///
/// # Safety
/// The backend is started; `out` has room for width * height * 4 bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_readpixels(gl: *const GlState, x: c_int, y: c_int, width: c_int, height: c_int, out: *mut c_void) {
    ((*gl).fns.read_pixels)(x, y, width, height, GL_BGRA, GL_UNSIGNED_BYTE, out);
}

/// The copy of R_Mesh_CopyToTexture, to the texture bound on unit 0
///
/// # Safety
/// The backend is started.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_gl_copytotexture(gl: *mut GlState, tx: c_int, ty: c_int, sx: c_int, sy: c_int, width: c_int, height: c_int) {
    let gl = &mut *gl;
    gl.select_unit(0);
    (gl.fns.copy_tex_sub_image_2d)(GL_TEXTURE_2D, 0, tx, ty, sx, sy, width, height);
}

/// `xrs_glcapture_t`: the parts of cls.capturevideo for the GPU
#[repr(C)]
pub struct Capture {
    /// frames on their way from the GPU, used in turn
    pbos: *mut [c_uint; PBOS],
    pboindex: *mut c_uint,
    /// framebuffer and its texture, for scaling; 0 if the video has the size of the screen
    fbo: *mut c_uint,
    fbotex: *mut c_uint,
    /// size of the video and the screen
    width: c_int,
    height: c_int,
    screenwidth: c_int,
    screenheight: c_int,
    framestepframe: c_int,
    /// writeVideoFrame
    write: Option<unsafe extern "C" fn(c_int, *mut u8)>,
}

/// GL_CaptureVideo_BeginVideo
///
/// # Safety
/// The backend is started; `c` is valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_capture_begin(gl: *mut GlState, c: *const Capture) {
    let (gl, c) = (&mut *gl, &*c);
    let f = &gl.fns;
    (f.gen_buffers)(PBOS as c_int, c.pbos as *mut c_uint);
    for pbo in *c.pbos {
        (gl.bind_buffer)(GL_PIXEL_PACK_BUFFER, pbo);
        // allocate memory and leave it uninitialised
        (f.buffer_data)(GL_PIXEL_PACK_BUFFER, c.width.wrapping_mul(c.height).wrapping_mul(4) as isize, null(), GL_DYNAMIC_READ);
    }
    (gl.bind_buffer)(GL_PIXEL_PACK_BUFFER, 0);

    if c.width == c.screenwidth && c.height == c.screenheight {
        *c.fbo = 0;
        return;
    }
    (f.gen_framebuffers)(1, c.fbo);
    (f.bind_framebuffer)(GL_FRAMEBUFFER, *c.fbo);
    (f.gen_textures)(1, c.fbotex);
    (gl.bind_texture)(GL_TEXTURE_2D, *c.fbotex);
    // uninitialised as well; the internal format is that of TEXTYPE_COLORBUFFER
    (f.tex_image_2d)(GL_TEXTURE_2D, 0, GL_RGBA as c_int, c.width, c.height, 0, GL_RGBA, GL_UNSIGNED_BYTE, null());
    (f.framebuffer_texture_2d)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, *c.fbotex, 0);
    (gl.bind_texture)(GL_TEXTURE_2D, 0);
    (f.bind_framebuffer)(GL_FRAMEBUFFER, 0);
}

/// GL_CaptureVideo_VideoFrame: starts copying the newest frame, and saves the oldest one, which should be there by now.
///
/// # Safety
/// After `xrs_gl_capture_begin`.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_capture_frame(gl: *mut GlState, c: *const Capture, newframestepframenum: c_int) {
    let c = &*c;
    let after = |i: usize| if i + 1 >= PBOS { 0 } else { i + 1 };
    let newest = after(*c.pboindex as usize);
    *c.pboindex = newest as c_uint;
    let oldest = after(newest);

    let g = &mut *gl;
    // ensure we'll read from the default framebuffer
    g.set_render_target(0);
    let f = &g.fns;
    let fbo = *c.fbo;
    if fbo != 0 {
        // scale it with linear filtering
        (f.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, fbo);
        (f.blit_framebuffer)(0, 0, c.screenwidth, c.screenheight, 0, 0, c.width, c.height, GL_COLOR_BUFFER_BIT, GL_LINEAR as u32);
        (f.bind_framebuffer)(GL_READ_FRAMEBUFFER, fbo);
    }
    (g.bind_buffer)(GL_PIXEL_PACK_BUFFER, (*c.pbos)[newest]);
    (f.read_pixels)(0, 0, c.width, c.height, GL_BGRA, GL_UNSIGNED_BYTE, core::ptr::null_mut());
    if fbo != 0 {
        (f.bind_framebuffer)(GL_FRAMEBUFFER, 0);
    }

    // the oldest frame: waits if it is still not ready. The first ones have nothing in them (the number starts at 1).
    if newframestepframenum >= PBOS as c_int {
        (g.bind_buffer)(GL_PIXEL_PACK_BUFFER, (*c.pbos)[oldest]);
        let pixels = (f.map_buffer)(GL_PIXEL_PACK_BUFFER, GL_READ_ONLY) as *mut u8;
        if let (false, Some(write)) = (pixels.is_null(), c.write) {
            write(newframestepframenum.wrapping_sub(c.framestepframe), pixels);
            ((*gl).fns.unmap_buffer)(GL_PIXEL_PACK_BUFFER);
        }
    }
    ((*gl).bind_buffer)(GL_PIXEL_PACK_BUFFER, 0);
}

/// GL_CaptureVideo_EndVideo: saves the frames that are still on their way.
///
/// # Safety
/// After `xrs_gl_capture_begin`.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_capture_end(gl: *mut GlState, c: *const Capture) {
    for i in 1..PBOS as c_int {
        xrs_gl_capture_frame(gl, c, (*c).framestepframe.wrapping_add(i));
    }
    let f = &(*gl).fns;
    (f.delete_textures)(1, (*c).fbotex);
    (f.delete_framebuffers)(1, (*c).fbo);
    (f.delete_buffers)(PBOS as c_int, (*c).pbos as *const c_uint);
}
