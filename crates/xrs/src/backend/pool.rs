// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_textures.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The texture manager: its state, what it needs of the engine, the pools, and what is done to all textures at once.

use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::null_mut;

use super::gl::*;
use crate::glstate::*;
use crate::vmstr::bytes;

/// TEXTUREPOOL_SENTINEL
const SENTINEL: u32 = 0xC0DE_DBAD;
/// target of GLTEXTURETYPE_*
const TARGETS: [u32; 3] = [GL_TEXTURE_2D, GL_TEXTURE_3D, GL_TEXTURE_CUBE_MAP];

/// `xrs_texenv_t`: what gl_textures.c gives the Rust of the engine. The numbers are settings, some are cvars.
#[repr(C)]
pub struct TexEnv {
    pub(super) gl: *const *mut GlState,
    pub(super) printf: Printf,
    pub(super) dprintf: Printf,
    /// Log_Printf, to a file
    pub(super) logprintf: unsafe extern "C" fn(*const c_char, *const c_char, ...),
    pub(super) host_error: unsafe extern "C" fn(*const c_char, ...) -> !,
    pub(super) sys_error: unsafe extern "C" fn(*const c_char, ...) -> !,
    /// memory full of zeroes that is freed with the texture manager
    pub(super) alloc: unsafe extern "C" fn(usize) -> *mut c_void,
    /// memory full of zeroes for the moment
    pub(super) alloc_temp: unsafe extern "C" fn(usize) -> *mut c_void,
    pub(super) free: unsafe extern "C" fn(*mut c_void),
    /// a zeroed texture, and giving it back
    pub(super) alloc_texture: unsafe extern "C" fn() -> *mut GlTexture,
    pub(super) free_texture: unsafe extern "C" fn(*mut GlTexture),
    /// changes the cvar
    pub(super) set_anisotropy: unsafe extern "C" fn(c_int),
    pub(super) keepalive: unsafe extern "C" fn(),
    /// FS_LoadFile (into temporary memory) and FS_WriteFile
    pub(super) load_file: unsafe extern "C" fn(*const c_char, *mut i64) -> *mut u8,
    pub(super) write_file: unsafe extern "C" fn(*const c_char, *const c_void, i64) -> c_int,
    pub(super) white: *const *const GlTexture,
    pub(super) gl_version: *const *const c_char,
    pub(super) limits: TexLimits,
    pub(super) picmip: Picmip,
    pub(super) lerpimages: *const c_int,
    pub(super) anisotropy: *const c_int,
    pub(super) max_anisotropy: *const c_int,
    pub(super) compression: *const c_int,
    pub(super) dds_alphamode: *const c_int,
    pub(super) dds_logfailure: *const c_int,
    pub(super) dds_swdecode: *const c_int,
    /// textype_t that colors have to be converted to, or 0
    pub(super) forcetextype: *const c_int,
    // vid.support
    pub(super) s3tc: *const bool,
    pub(super) srgb: *const bool,
    pub(super) filter_anisotropic: *const bool,
    // what gl_texturemode sets
    pub(super) filter_force: *mut bool,
    pub(super) filter_min: *mut c_int,
    pub(super) filter_mag: *mut c_int,
}

/// `xrs_texstate_t`
#[repr(C)]
pub struct Textures {
    pub(super) env: *const TexEnv,
    pools: *mut TexPool,
    /// for uploads, freed at the end of the frame
    buffers: [*mut u8; 2],
    buffersize: c_int,
    /// GL_TEXTURE_COMPRESSION_HINT as set in this context, 0 if not yet
    pub(super) hint: c_int,
    /// gl_texture_anisotropy as it was last frame
    anisotropy: c_int,
    /// whether there was a last frame
    hadframe: bool,
}

/// the pools or the textures in a list
unsafe fn list<T>(first: *mut T, next: impl Fn(&T) -> *mut T) -> impl Iterator<Item = *mut T> {
    core::iter::successors((!first.is_null()).then_some(first), move |&p| Some(next(&*p)).filter(|n| !n.is_null()))
}

impl Textures {
    pub(super) fn env(&self) -> &'static TexEnv {
        // SAFETY: a constant of gl_textures.c
        unsafe { &*self.env }
    }

    /// R_MakeResizeBufferBigger: the two buffers, with room for `size` bytes each
    pub(super) unsafe fn buffers(&mut self, size: c_int) -> [*mut u8; 2] {
        if self.buffersize < size {
            self.free_buffers();
            self.buffersize = size;
            self.buffers = [0; 2].map(|_| (self.env().alloc)(size as usize) as *mut u8);
        }
        self.buffers
    }

    unsafe fn free_buffers(&mut self) {
        self.buffersize = 0;
        for b in core::mem::replace(&mut self.buffers, [null_mut(); 2]) {
            if !b.is_null() {
                (self.env().free)(b as *mut c_void);
            }
        }
    }

    /// all textures of all pools
    unsafe fn all(&self) -> impl Iterator<Item = *mut GlTexture> {
        list(self.pools, |p| p.next).flat_map(|p| unsafe { list((*p).textures, |t| t.chain) })
    }
}

/// Binds a texture on unit 0, and after `f`, which gets its target, what the engine has bound there.
#[inline]
pub(super) unsafe fn with_bound<R>(gl: *mut GlState, glt: &GlTexture, f: impl FnOnce(&GlState, u32) -> R) -> R {
    let gl = &mut *gl;
    gl.select_unit(0);
    let target = target(glt);
    (gl.bind_texture)(target, glt.texnum as u32);
    let r = f(gl, target);
    (gl.bind_texture)(target, gl.bound(target as c_int) as u32);
    r
}

pub(super) fn target(glt: &GlTexture) -> u32 {
    // (a renderbuffer has its textype there)
    TARGETS.get(glt.texturetype as usize).copied().unwrap_or(GL_TEXTURE_2D)
}

/// The GL part of r_textures_start
///
/// # Safety
/// A new context is current; `tex` is valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_start(tex: *mut Textures) {
    let tex = &mut *tex;
    tex.hint = 0;
    let f = &(**tex.env().gl).fns;
    // LadyHavoc: allow any alignment
    (f.pixel_storei)(GL_UNPACK_ALIGNMENT, 1);
    (f.pixel_storei)(GL_PACK_ALIGNMENT, 1);
}

/// The part of r_textures_shutdown before the memory is freed: frees all pools.
///
/// # Safety
/// The texture manager is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_stop(tex: *mut Textures) {
    while !(*tex).pools.is_null() {
        let mut pool = (*tex).pools;
        xrs_tex_freepool(tex, &mut pool);
    }
    (*tex).free_buffers();
}

/// R_AllocTexturePool
///
/// # Safety
/// The texture manager is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_allocpool(tex: *mut Textures) -> *mut TexPool {
    let tex = &mut *tex;
    let pool = (tex.env().alloc)(size_of::<TexPool>()) as *mut TexPool;
    pool.write(TexPool { sentinel: SENTINEL, textures: null_mut(), next: tex.pools });
    tex.pools = pool;
    pool
}

/// R_FreeTexturePool
///
/// # Safety
/// The texture manager is started; `pool` points to a pool, which gets NULL.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_freepool(tex: *mut Textures, pool: *mut *mut TexPool) {
    let env = (*tex).env();
    let pool = pool.replace(null_mut());
    if (*pool).sentinel != SENTINEL {
        (env.host_error)(c"R_FreeTexturePool: pool already freed".as_ptr());
    }
    let mut link = &raw mut (*tex).pools;
    while *link != pool {
        if (*link).is_null() {
            (env.host_error)(c"R_FreeTexturePool: pool not linked".as_ptr());
        }
        link = &raw mut (**link).next;
    }
    *link = (*pool).next;
    while !(*pool).textures.is_null() {
        xrs_tex_free(tex, (*pool).textures);
    }
    (env.free)(pool as *mut c_void);
}

/// R_FreeTexture
///
/// # Safety
/// The texture manager is started; `glt` is NULL (an error) or one of its textures, and gone afterwards.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_free(tex: *mut Textures, glt: *mut GlTexture) {
    let env = (*tex).env();
    if glt.is_null() {
        (env.host_error)(c"R_FreeTexture: texture == NULL".as_ptr());
    }
    if !tex_unlink(glt) {
        (env.host_error)(c"R_FreeTexture: texture \"%s\" not linked in pool".as_ptr(), (*glt).identifier.as_ptr());
    }
    let gl = *env.gl;
    let g = &*glt;
    xrs_gl_unbindtexture(gl, g.texnum);
    if g.texnum != 0 {
        ((*gl).fns.delete_textures)(1, &(g.texnum as u32));
    }
    if g.renderbuffernum != 0 {
        ((*gl).fns.delete_renderbuffers)(1, &(g.renderbuffernum as u32));
    }
    // the C leaks bufferpixels until the renderer shuts down
    for memory in [g.inputtexels, g.bufferpixels] {
        if !memory.is_null() {
            (env.free)(memory as *mut c_void);
        }
    }
    (env.free_texture)(glt);
}

/// the filters by their names, for reduced and enlarged textures
const MODES: [(&CStr, c_int, c_int); 6] = [
    (c"GL_NEAREST", GL_NEAREST, GL_NEAREST),
    (c"GL_LINEAR", GL_LINEAR as c_int, GL_LINEAR as c_int),
    (c"GL_NEAREST_MIPMAP_NEAREST", GL_NEAREST_MIPMAP_NEAREST, GL_NEAREST),
    (c"GL_LINEAR_MIPMAP_NEAREST", GL_LINEAR_MIPMAP_NEAREST, GL_LINEAR as c_int),
    (c"GL_NEAREST_MIPMAP_LINEAR", GL_NEAREST_MIPMAP_LINEAR, GL_NEAREST),
    (c"GL_LINEAR_MIPMAP_LINEAR", GL_LINEAR_MIPMAP_LINEAR, GL_LINEAR as c_int),
];

/// GL_TextureMode_f: the command gl_texturemode with its arguments, NULL if they are missing
///
/// # Safety
/// The texture manager is started; the arguments are NULL or strings.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_mode(tex: *const Textures, mode: *const c_char, force: *const c_char) {
    let env = (*tex).env();
    if mode.is_null() {
        (env.printf)(c"Texture mode is %sforced\n".as_ptr(), if *env.filter_force { c"" } else { c"not " }.as_ptr());
        match MODES.iter().find(|m| m.1 == *env.filter_min) {
            Some(m) => (env.printf)(c"%s\n".as_ptr(), m.0.as_ptr()),
            None => (env.printf)(c"current filter is unknown???\n".as_ptr()),
        }
        return;
    }
    let Some(&(_, min, mag)) = MODES.iter().find(|m| m.0.to_bytes().eq_ignore_ascii_case(bytes(mode))) else {
        (env.printf)(c"bad filter name\n".as_ptr());
        return;
    };
    let force = !force.is_null() && bytes(force).eq_ignore_ascii_case(b"force");
    (*env.filter_min, *env.filter_mag, *env.filter_force) = (min, mag, force);
    // change all textures that were uploaded already
    for glt in (*tex).all() {
        let g = &mut *glt;
        if g.texnum != 0 && (force || g.flags & (TEXF_FORCENEAREST | TEXF_FORCELINEAR) == 0) {
            g.paramsknown = false;
            with_bound(*env.gl, g, |gl, target| {
                (gl.fns.tex_parameteri)(target, GL_TEXTURE_MIN_FILTER, if g.flags & TEXF_MIPMAP != 0 { min } else { mag });
                (gl.fns.tex_parameteri)(target, GL_TEXTURE_MAG_FILTER, mag);
            });
        }
    }
}

/// R_Textures_Frame: frees the buffers, and applies a changed gl_texture_anisotropy to all textures.
///
/// # Safety
/// The texture manager is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_frame(tex: *mut Textures) {
    let tex = &mut *tex;
    let env = tex.env();
    tex.free_buffers();
    if tex.anisotropy == *env.anisotropy {
        return;
    }
    tex.anisotropy = bound_anisotropy(env);
    (env.set_anisotropy)(tex.anisotropy);
    // ignore the first difference, any textures loaded by now probably had the same value
    if !core::mem::replace(&mut tex.hadframe, true) {
        return;
    }
    for glt in tex.all() {
        let g = &mut *glt;
        if g.texnum != 0 && g.flags & TEXF_MIPMAP != 0 {
            g.paramsknown = false;
            with_bound(*env.gl, g, |gl, target| (gl.fns.tex_parameteri)(target, GL_TEXTURE_MAX_ANISOTROPY, tex.anisotropy));
        }
    }
}

/// gl_texture_anisotropy as far as the driver allows it
pub(super) unsafe fn bound_anisotropy(env: &TexEnv) -> c_int {
    let wanted = *env.anisotropy;
    if wanted >= 1 { wanted.min(*env.max_anisotropy) } else { 1 }
}

/// number of textures, their size in GL, and what they had originally
#[derive(Clone, Copy, Default)]
struct Sum(c_int, c_int, c_int);

impl Sum {
    fn add(&mut self, b: Sum) {
        *self = Sum(self.0.wrapping_add(b.0), self.1.wrapping_add(b.1), self.2.wrapping_add(b.2));
    }

    /// number and megabytes
    fn show(self) -> (c_int, f64, f64) {
        (self.0, self.1 as f64 / 1048576.0, self.2 as f64 / 1048576.0)
    }

    fn without(self, b: Sum) -> Sum {
        Sum(self.0.wrapping_sub(b.0), self.1.wrapping_sub(b.1), self.2.wrapping_sub(b.2))
    }
}

/// R_TextureStats_Print
///
/// # Safety
/// The texture manager is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_stats(tex: *const Textures, printeach: bool, printpool: bool, printtotal: bool) {
    let env = (*tex).env();
    if printeach {
        (env.printf)(c"glsize input loaded mip alpha name\n".as_ptr());
    }
    // of all textures, and of those that are in GL
    let (mut all, mut allloaded) = (Sum::default(), Sum::default());
    for pool in list((*tex).pools, |p| p.next) {
        let (mut total, mut loaded) = (Sum::default(), Sum::default());
        for glt in list((*pool).textures, |t| t.chain) {
            let g = &*glt;
            let size = tex_texeldatasize(&env.limits, g);
            let one = Sum(1, size, g.inputdatasize);
            let isloaded = g.texnum != 0 || g.renderbuffernum != 0;
            total.add(one);
            if isloaded {
                loaded.add(one);
            }
            if printeach {
                let brackets = |on: bool| if on { (b'[' as c_int, b']' as c_int) } else { (b' ' as c_int, b' ' as c_int) };
                let (a, b) = brackets(isloaded);
                let (c, d) = brackets(!g.inputtexels.is_null());
                let word = |on: bool, yes: &'static CStr, no: &'static CStr| if on { yes } else { no }.as_ptr();
                let kb = |size: c_int| size.wrapping_add(1023) / 1024;
                (env.printf)(
                    c"%c%4i%c%c%4i%c %-24s %s %s %s %s\n".as_ptr(),
                    a, kb(size), b, c, kb(g.inputdatasize), d, (*g.textype).name,
                    word(isloaded, c"loaded", c"      "), word(g.flags & TEXF_MIPMAP != 0, c"mip", c"   "), word(g.flags & TEXF_ALPHA != 0, c"alpha", c"     "), g.identifier.as_ptr(),
                );
            }
        }
        if printpool {
            let (t, l, o) = (total.show(), loaded.show(), total.without(loaded).show());
            (env.printf)(
                c"texturepool %10p total: %i (%.3fMB, %.3fMB original), uploaded %i (%.3fMB, %.3fMB original), upload on demand %i (%.3fMB, %.3fMB original)\n".as_ptr(),
                pool as *const c_void, t.0, t.1, t.2, l.0, l.1, l.2, o.0, o.1, o.2,
            );
        }
        all.add(total);
        allloaded.add(loaded);
    }
    if printtotal {
        let (t, l, o) = (all.show(), allloaded.show(), all.without(allloaded).show());
        (env.printf)(
            c"textures total: %i (%.3fMB, %.3fMB original), uploaded %i (%.3fMB, %.3fMB original), upload on demand %i (%.3fMB, %.3fMB original)\n".as_ptr(),
            t.0, t.1, t.2, l.0, l.1, l.2, o.0, o.1, o.2,
        );
    }
}
