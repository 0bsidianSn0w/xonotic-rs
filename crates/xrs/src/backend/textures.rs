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

//! Creating, uploading and updating textures.

use core::ffi::{c_char, c_int, c_void};
use core::ptr::{null, null_mut};

use super::gl::*;
use super::pool::*;
use crate::glstate::*;
use crate::image::pixels::{xrs_image_copymux, xrs_image_makelinearfromsrgb};
use crate::vmstr::bytes;

/// The format of a texture type; one that doesn't exist is an error.
pub(super) unsafe fn type_info(env: &TexEnv, textype: c_int, flags: c_int) -> &'static TexTypeInfo {
    match tex_type_info(textype, flags, *env.s3tc) {
        Some(info) => info,
        None => (env.host_error)(c"R_GetTexTypeInfo: unknown texture format %i with flags %x".as_ptr(), textype, flags),
    }
}

/// GL_SetupTextureParameters of the bound texture
pub(super) unsafe fn setup_parameters(tex: &Textures, gl: &GlState, target: u32, glt: &mut GlTexture) {
    let env = tex.env();
    let mut anisotropy = 0;
    if *env.filter_anisotropic && glt.flags & TEXF_MIPMAP != 0 {
        anisotropy = bound_anisotropy(env);
        if *env.anisotropy != anisotropy {
            (env.set_anisotropy)(anisotropy);
        }
    }
    let [min, mag] = tex_filters(glt.flags, *env.filter_force, *env.filter_min, *env.filter_mag);
    let params = [min, mag, anisotropy];
    // they stay with the texture, so a texture that is only uploaded again has them
    if glt.paramsknown && glt.params == params {
        return;
    }
    let set = |parameter, value| (gl.fns.tex_parameteri)(target, parameter, value);
    if anisotropy != 0 {
        set(GL_TEXTURE_MAX_ANISOTROPY, anisotropy);
    }
    set(GL_TEXTURE_MIN_FILTER, min);
    set(GL_TEXTURE_MAG_FILTER, mag);
    if !glt.paramsknown {
        // these depend only on what the texture was made with
        let wrap = if glt.flags & TEXF_CLAMP != 0 { GL_CLAMP_TO_EDGE } else { GL_REPEAT } as c_int;
        set(GL_TEXTURE_WRAP_S, wrap);
        set(GL_TEXTURE_WRAP_T, wrap);
        if glt.texturetype == GLTEXTURETYPE_3D {
            set(GL_TEXTURE_WRAP_R, wrap);
        }
        let compare = match (*glt.textype).textype {
            TEXTYPE_SHADOWMAP16_COMP | TEXTYPE_SHADOWMAP24_COMP => Some(GL_COMPARE_R_TO_TEXTURE),
            TEXTYPE_SHADOWMAP16_RAW | TEXTYPE_SHADOWMAP24_RAW => Some(GL_NONE),
            _ => None,
        };
        if let Some(mode) = compare {
            set(GL_TEXTURE_COMPARE_MODE, mode as c_int);
            set(GL_TEXTURE_COMPARE_FUNC, GL_LEQUAL as c_int);
        }
    }
    glt.params = params;
    glt.paramsknown = true;
}

/// rows of a texture, with their pixels
struct Region {
    data: *const u8,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
}

/// R_UploadPartialTexture
#[inline]
unsafe fn upload_part(tex: &Textures, glt: &GlTexture, r: Region) {
    let env = tex.env();
    let whole = glt.inputwidth == glt.tilewidth && glt.inputheight == glt.tileheight && glt.tiledepth == 1;
    if r.data.is_null() || glt.texturetype != GLTEXTURETYPE_2D || (*glt.textype).textype == TEXTYPE_PALETTE || glt.flags & (TEXF_MIPMAP | TEXF_PICMIP) != 0 || !whole {
        no_part(env, glt, r.data.is_null());
    }
    with_bound(*env.gl, glt, |gl, target| {
        (gl.fns.tex_sub_image_2d)(target, 0, r.x, r.y, r.width, r.height, glt.glformat as u32, glt.gltype as u32, r.data as *const c_void);
    });
}

/// Says why there can't be an update of a part of this texture.
#[cold]
unsafe fn no_part(env: &TexEnv, glt: &GlTexture, nodata: bool) -> ! {
    let message = if nodata {
        c"R_UploadPartialTexture \"%s\": partial update with NULL pixels"
    } else if glt.texturetype != GLTEXTURETYPE_2D {
        c"R_UploadPartialTexture \"%s\": partial update of type other than 2D"
    } else if (*glt.textype).textype == TEXTYPE_PALETTE {
        c"R_UploadPartialTexture \"%s\": partial update of paletted texture"
    } else if glt.flags & (TEXF_MIPMAP | TEXF_PICMIP) != 0 {
        c"R_UploadPartialTexture \"%s\": partial update not supported with MIPMAP or PICMIP flags"
    } else {
        c"R_UploadPartialTexture \"%s\": partial update not supported with stretched or special textures"
    };
    (env.sys_error)(message.as_ptr(), glt.identifier.as_ptr())
}

/// R_UploadFullTexture: `data` is NULL or holds `datasize` bytes.
unsafe fn upload_full(tex: &mut Textures, glt: &mut GlTexture, data: *const u8, datasize: usize) {
    let env = tex.env();
    let input = [glt.inputwidth, glt.inputheight, glt.inputdepth];
    if glt.texturetype != GLTEXTURETYPE_2D && [glt.tilewidth, glt.tileheight, glt.tiledepth] != input {
        (env.sys_error)(c"R_UploadFullTexture \"%s\": stretch uploads allowed only on 2D textures\n".as_ptr(), glt.identifier.as_ptr());
    }
    if glt.texnum == 0 {
        return; // renderbuffer
    }
    let hint = if *env.compression >= 2 { GL_NICEST } else { GL_FASTEST };
    // (the binding is not looked at in between, so `glt` can be changed)
    let g = &raw mut *glt;
    with_bound(*env.gl, glt, |gl, target| {
        let g = &mut *g;
        if tex.hint != hint as c_int {
            tex.hint = hint as c_int;
            (gl.fns.hint)(GL_TEXTURE_COMPRESSION_HINT, hint);
        }
        let (internalformat, format, gltype) = (g.glinternalformat, g.glformat as u32, g.gltype as u32);
        let image = |side: c_int, level, [w, h, d]: [c_int; 3], pixels| match g.texturetype {
            GLTEXTURETYPE_3D => (gl.fns.tex_image_3d)(target, level, internalformat as u32, w, h, d, 0, format, gltype, pixels),
            GLTEXTURETYPE_CUBEMAP => (gl.fns.tex_image_2d)(GL_TEXTURE_CUBE_MAP_POSITIVE_X + side as u32, level, internalformat, w, h, 0, format, gltype, pixels),
            _ => (gl.fns.tex_image_2d)(target, level, internalformat, w, h, 0, format, gltype, pixels),
        };
        if !tex_uploadfull(g, data, datasize, *env.lerpimages, |size| tex.buffers(size), image) {
            (env.printf)(c"^1R_UploadFullTexture \"%s\": %ix%ix%i is too big\n".as_ptr(), g.identifier.as_ptr(), input[0], input[1], input[2]);
        }
        setup_parameters(tex, gl, target, g);
    });
}

/// A new texture in a pool, with everything but what depends on how it gets into GL.
///
/// # Safety
/// `pool` is a pool; `identifier` is NULL or a string.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn new_texture(env: &TexEnv, pool: *mut TexPool, identifier: *const c_char, texturetype: c_int, info: &'static TexTypeInfo, flags: c_int, input: [c_int; 3], inputdatasize: c_int) -> *mut GlTexture {
    let glt = (env.alloc_texture)();
    let g = &mut *glt;
    if !identifier.is_null() {
        let name = bytes(identifier);
        let len = name.len().min(g.identifier.len() - 1);
        core::ptr::copy_nonoverlapping(identifier, g.identifier.as_mut_ptr(), len);
    }
    g.pool = pool;
    [g.inputwidth, g.inputheight, g.inputdepth] = input;
    g.inputdatasize = inputdatasize;
    g.flags = flags;
    g.textype = info;
    g.texturetype = texturetype;
    g.glinternalformat = info.glinternalformat;
    g.glformat = info.glformat;
    g.gltype = info.gltype;
    g.bytesperpixel = info.internalbytesperpixel;
    g.sides = if texturetype == GLTEXTURETYPE_CUBEMAP { 6 } else { 1 };
    g.gltexturetypeenum = target(g) as c_int;
    tex_link(&raw mut (*pool).textures, glt);
    glt
}

/// Pixels that may have been converted, in temporary memory then.
struct Pixels {
    data: *const u8,
    temp: *mut u8,
}

impl Pixels {
    /// Makes the pixels those that `convert` writes to its second argument. Without any they become 0.
    unsafe fn convert(&mut self, env: &TexEnv, size: c_int, convert: impl FnOnce(*const u8, *mut u8)) {
        let old = self.temp;
        self.temp = (env.alloc_temp)(size as usize) as *mut u8;
        if !self.data.is_null() {
            convert(self.data, self.temp);
        }
        self.data = self.temp;
        if !old.is_null() {
            (env.free)(old as *mut c_void);
        }
    }

    unsafe fn free(self, env: &TexEnv) {
        if !self.temp.is_null() {
            (env.free)(self.temp as *mut c_void);
        }
    }
}

/// R_SetupTexture. NULL for a size that is not possible. `miplevel` -1: the texture has its original size, so
/// gl_picmip has to be applied.
///
/// # Safety
/// The texture manager is started; `pool` is a pool, `data` NULL or the pixels, `palette` 256 colors if the type is
/// one with a palette; it has to stay.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_tex_load(
    tex: *mut Textures, pool: *mut TexPool, identifier: *const c_char, width: c_int, height: c_int, depth: c_int, sides: c_int, flags: c_int, miplevel: c_int, textype: c_int, texturetype: c_int,
    data: *const u8, palette: *const u32,
) -> *mut GlTexture {
    let tex = &mut *tex;
    let env = tex.env();
    let (mut flags, mut textype) = (flags, textype);

    // sizes may come from a file the server made us download
    let info = type_info(env, textype, flags);
    if !tex_validsize(width, height, depth, sides, info.inputbytesperpixel.max(4)) {
        (env.printf)(c"R_LoadTexture: bogus texture size (%dx%dx%dx%dbppx%dsides)\n".as_ptr(), width, height, depth, info.inputbytesperpixel * 8, sides);
        return null_mut();
    }
    let numpixels = width * height * depth * sides;
    let mut pixels = Pixels { data, temp: null_mut() };

    // see if we need to swap red and blue (BGRA <-> RGBA conversion)
    let force = *env.forcetextype;
    if textype == TEXTYPE_PALETTE && force == TEXTYPE_RGBA {
        pixels.convert(env, numpixels * 4, |data, out| tex_palettetorgba(data, out, numpixels, palette));
        textype = TEXTYPE_RGBA;
    }
    let swapped = match (textype, force) {
        (TEXTYPE_RGBA, TEXTYPE_BGRA) | (TEXTYPE_BGRA, TEXTYPE_RGBA) => Some(force),
        (TEXTYPE_SRGB_RGBA, TEXTYPE_BGRA) | (TEXTYPE_SRGB_BGRA, TEXTYPE_RGBA) => Some(force + SRGB_OFFSET_COLOR),
        _ => None,
    };
    if let Some(swapped) = swapped {
        textype = swapped;
        pixels.convert(env, numpixels * 4, |data, out| xrs_image_copymux(out, data, width, height * depth * sides, false, false, false, 4, 4, [2, 1, 0, 3].as_ptr()));
    }

    // if sRGB texture formats are not supported, convert input to linear and upload as normal types
    if !*env.srgb {
        let linear = match textype {
            TEXTYPE_SRGB_DXT1..=TEXTYPE_SRGB_DXT5 => Some(textype - SRGB_OFFSET_DXT),
            TEXTYPE_SRGB_RGBA | TEXTYPE_SRGB_BGRA => Some(textype - SRGB_OFFSET_COLOR),
            _ => None,
        };
        if textype == TEXTYPE_SRGB_PALETTE {
            textype = TEXTYPE_PALETTE; // (not converted)
        } else if let Some(linear) = linear {
            textype = linear;
            if !pixels.temp.is_null() {
                xrs_image_makelinearfromsrgb(pixels.temp, pixels.temp, numpixels);
            } else if !pixels.data.is_null() {
                pixels.convert(env, numpixels * 4, |data, out| xrs_image_makelinearfromsrgb(out, data, numpixels));
            }
        }
    }

    let inputbytesperpixel = type_info(env, textype, flags).inputbytesperpixel;
    let size = numpixels * inputbytesperpixel;
    if size < 1 {
        pixels.free(env);
        (env.printf)(c"R_LoadTexture: bogus texture size (%dx%dx%dx%dbppx%dsides = %d bytes)\n".as_ptr(), width, height, depth, inputbytesperpixel * 8, sides, size);
        return null_mut();
    }

    // set the alpha flag as the format has it, and clear it if the texture has no transparent pixels
    let alpha = flags & TEXF_ALPHA != 0;
    let alpha = match textype {
        TEXTYPE_PALETTE | TEXTYPE_SRGB_PALETTE => alpha && !pixels.data.is_null() && tex_hasalpha_palette(pixels.data, size, palette),
        TEXTYPE_RGBA | TEXTYPE_BGRA | TEXTYPE_SRGB_RGBA | TEXTYPE_SRGB_BGRA => alpha && !pixels.data.is_null() && tex_hasalpha(pixels.data, size),
        TEXTYPE_SHADOWMAP16_COMP..=TEXTYPE_SHADOWMAP24_RAW | TEXTYPE_DXT1 | TEXTYPE_SRGB_DXT1 => alpha,
        TEXTYPE_ALPHA..=TEXTYPE_COLORBUFFER32F => true,
        _ => (env.sys_error)(c"R_LoadTexture: unknown texture type".as_ptr()),
    };
    flags = if alpha { flags | TEXF_ALPHA } else { flags & !TEXF_ALPHA };

    let glt = new_texture(env, pool, identifier, texturetype, type_info(env, textype, flags), flags, [width, height, depth], size);
    let g = &mut *glt;
    g.miplevel = if miplevel < 0 { xrs_tex_picmip(&env.picmip, flags) } else { miplevel };
    g.palette = palette;
    [g.tilewidth, g.tileheight, g.tiledepth, g.miplevels] = image_size(&env.limits, texturetype, flags, g.miplevel, [width, height, depth]);
    ((**env.gl).fns.gen_textures)(1, &raw mut g.texnum as *mut u32);

    // without data it is a blank texture for dynamic rendering
    upload_full(tex, g, pixels.data, size as usize);
    if flags & TEXF_ALLOWUPDATES != 0 {
        g.bufferpixels = (env.alloc)(buffer_size(g)) as *mut u8;
    }
    pixels.free(env);
    glt
}

/// bytes of bufferpixels
fn buffer_size(g: &GlTexture) -> usize {
    [g.tilewidth, g.tileheight, g.tiledepth, g.sides, g.bytesperpixel].iter().map(|&n| n as usize).product()
}

/// R_LoadTextureRenderBuffer
///
/// # Safety
/// The texture manager is started; `pool` is a pool.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_renderbuffer(tex: *mut Textures, pool: *mut TexPool, identifier: *const c_char, width: c_int, height: c_int, textype: c_int) -> *mut GlTexture {
    let env = (*tex).env();
    let info = type_info(env, textype, TEXF_RENDERTARGET | TEXF_CLAMP);
    let flags = TEXF_RENDERTARGET | TEXF_CLAMP | TEXF_FORCENEAREST;
    let size = width.wrapping_mul(height).wrapping_mul(info.internalbytesperpixel);
    // (it has its textype for a texturetype)
    let glt = new_texture(env, pool, identifier, textype, info, flags, [width, height, 1], size);
    let g = &mut *glt;
    g.glisdepthstencil = textype == TEXTYPE_DEPTHBUFFER24STENCIL8;
    [g.tilewidth, g.tileheight, g.tiledepth, g.miplevels] = image_size(&env.limits, textype, flags, 0, [width, height, 1]);
    let f = &(**env.gl).fns;
    (f.gen_renderbuffers)(1, &raw mut g.renderbuffernum as *mut u32);
    (f.bind_renderbuffer)(GL_RENDERBUFFER, g.renderbuffernum as u32);
    (f.renderbuffer_storage)(GL_RENDERBUFFER, g.glinternalformat as u32, g.tilewidth, g.tileheight);
    (f.bind_renderbuffer)(GL_RENDERBUFFER, 0);
    glt
}

/// R_UpdateTexture: new pixels for a part of a texture made with TEXF_ALLOWUPDATES, or for all of another one.
/// `combine`: 0 uploads them now, 1 when the texture is used, 2 all of the texture then.
///
/// # Safety
/// The texture manager is started; `glt` is NULL (an error) or a texture, `data` too or has the pixels.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_tex_update(tex: *mut Textures, glt: *mut GlTexture, data: *const u8, x: c_int, y: c_int, z: c_int, width: c_int, height: c_int, depth: c_int, combine: c_int) {
    if data.is_null() || glt.is_null() || (*glt).texnum == 0 {
        return no_update((*tex).env(), glt, data);
    }
    let (tex, g) = (&mut *tex, &mut *glt);
    if g.bufferpixels.is_null() {
        return upload_full(tex, g, data, g.inputdatasize as usize);
    }
    // depth and sides are not fully implemented here - can still do full updates but not partial.
    if g.inputdepth != 1 || g.sides != 1 {
        (tex.env().host_error)(c"R_UpdateTexture on buffered texture that is not 2D\n".as_ptr());
    }
    if !tex_store(g, data, x, y, z, width, height, depth, combine) {
        (tex.env().host_error)(
            c"R_UpdateTexture on buffered texture with out of bounds coordinates (%i %i %i to %i %i %i is not within 0 0 0 to %i %i %i)".as_ptr(),
            x, y, z, x.wrapping_add(width), y.wrapping_add(height), z.wrapping_add(depth), g.tilewidth, g.tileheight, g.tiledepth,
        );
    }
    if combine == 0 {
        upload_part(tex, g, Region { data, x, y, width, height });
    }
}

/// Says what R_UpdateTexture is missing.
#[cold]
unsafe fn no_update(env: &TexEnv, glt: *const GlTexture, data: *const u8) {
    if data.is_null() {
        (env.host_error)(c"R_UpdateTexture: no data supplied".as_ptr());
    }
    if glt.is_null() {
        (env.host_error)(c"R_UpdateTexture: no texture supplied".as_ptr());
    }
    let g = &*glt;
    (env.dprintf)(c"R_UpdateTexture: texture %p \"%s\" in pool %p has not been uploaded yet\n".as_ptr(), glt as *const c_void, g.identifier.as_ptr(), g.pool as *const c_void);
}

/// R_RealGetTexture: the name in GL of a texture (the white one for NULL) after its deferred updates
///
/// # Safety
/// The texture manager is started; `glt` is NULL or a texture.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_get(tex: *mut Textures, glt: *mut GlTexture) -> c_int {
    let env = (*tex).env();
    if glt.is_null() {
        return (**env.white).texnum;
    }
    if (*glt).flags & TEXF_DYNAMIC != 0 {
        (*glt).dirty = false;
        if let Some(update) = (*glt).updatecallback {
            update(glt, (*glt).updatecallback_data);
        }
    }
    let (tex, g) = (&mut *tex, &mut *glt);
    match tex_takechanges(g) {
        Changes::None => {}
        Changes::All => upload_full(tex, g, g.bufferpixels, buffer_size(g)),
        // the upload stride parameters are not set, so it is full width
        Changes::Rows(from, to) => {
            let data = g.bufferpixels.add(from as usize * g.tilewidth as usize * g.bytesperpixel as usize);
            upload_part(tex, g, Region { data, x: 0, y: from, width: g.tilewidth, height: to - from });
        }
    }
    g.texnum
}

/// R_ClearTexture: gives a texture undefined contents again.
///
/// # Safety
/// The texture manager is started; `glt` is a texture.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_clear(tex: *mut Textures, glt: *mut GlTexture) {
    upload_full(&mut *tex, &mut *glt, null(), 0);
}
