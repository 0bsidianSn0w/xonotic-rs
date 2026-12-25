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

//! Textures from and to DDS files.

use core::ffi::{c_char, c_int, c_void};
use core::ptr::null_mut;

use super::gl::*;
use super::pool::*;
use super::textures::*;
use crate::glstate::*;
use crate::vmstr::bytes;

/// R_LoadTextureDDSFile; NULL if there is no such file or it can't be used
///
/// # Safety
/// The texture manager is started; `pool` is a pool, `filename` a string, `hasalpha` and `avgcolor` are NULL or valid.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_tex_loaddds(tex: *mut Textures, pool: *mut TexPool, filename: *const c_char, srgb: bool, flags: c_int, hasalpha: *mut bool, avgcolor: *mut [f32; 4], miplevel: c_int, optional: bool) -> *mut GlTexture {
    let env = (*tex).env();
    let mut filesize = 0;
    let file = (env.load_file)(filename, &mut filesize);
    if file.is_null() {
        if *env.dds_logfailure >= 2 || *env.dds_logfailure != 0 && !optional {
            (env.logprintf)(c"ddstexturefailures.log".as_ptr(), c"%s\n".as_ptr(), filename);
        }
        return null_mut();
    }
    let mut d = Dds {
        flags,
        miplevel,
        alphamode: *env.dds_alphamode,
        swdecode: *env.dds_swdecode,
        s3tc: *env.s3tc,
        srgbsupported: *env.srgb,
        srgb,
        wantavgcolor: !avgcolor.is_null(),
        ..Default::default()
    };
    dds_load(&mut d, core::slice::from_raw_parts_mut(file, filesize.max(0) as usize));
    match d.unexpected {
        0 => {}
        n @ (2 | 4) => (env.printf)(c"^1%s: expecting DXT%i image without premultiplied alpha, got DXT%i image with premultiplied alpha\n".as_ptr(), filename, n + 1, n),
        n => (env.printf)(c"^1%s: expecting DXT%i image without premultiplied alpha, got DXT%i image without premultiplied alpha\n".as_ptr(), filename, n - 1, n),
    }
    if d.degraded {
        (env.dprintf)(c"WARNING: fake software decoding of compressed texture %s degraded quality\n".as_ptr(), filename);
    }
    if d.error != DdsError::Ok {
        (env.free)(file as *mut c_void);
        match d.error {
            DdsError::NotDds => (env.printf)(c"^1%s: not a DDS image\n".as_ptr(), filename),
            DdsError::UnknownFormat => (env.printf)(c"^1%s: unrecognized/unsupported DDS format\n".as_ptr(), filename),
            DdsError::Invalid(format) => (env.printf)(c"^1%s: invalid %s DDS image\n".as_ptr(), filename, format.as_ptr()),
            DdsError::Ok | DdsError::Unsupported => {}
        }
        return null_mut();
    }
    if !hasalpha.is_null() {
        *hasalpha = d.flags & TEXF_ALPHA != 0;
    }
    if !avgcolor.is_null() {
        *avgcolor = d.avgcolor;
    }

    let glt = new_texture(env, pool, filename, GLTEXTURETYPE_2D, type_info(env, d.textype, d.flags), d.flags, [d.width, d.height, 1], d.datasize);
    let g = &mut *glt;
    [g.tilewidth, g.tileheight, g.tiledepth, g.miplevels] = [d.width, d.height, 1, d.miplevels];

    // texture uploading can take a while, so make sure we're sending keepalives
    (env.keepalive)();

    ((**env.gl).fns.gen_textures)(1, &raw mut g.texnum as *mut u32);
    with_bound(*env.gl, &*glt, |gl, target| {
        for (i, l) in d.levels[..d.numlevels as usize].iter().enumerate() {
            let pixels = file.add(l.offset as usize) as *const c_void;
            if d.bytesperblock != 0 {
                (gl.fns.compressed_tex_image_2d)(target, i as c_int, g.glinternalformat as u32, l.width, l.height, 0, l.size, pixels);
            } else {
                (gl.fns.tex_image_2d)(target, i as c_int, g.glinternalformat, l.width, l.height, 0, g.glformat as u32, g.gltype as u32, pixels);
            }
        }
        if d.miplevels >= 1 && !d.mipcomplete {
            (gl.fns.tex_parameteri)(target, GL_TEXTURE_MAX_LEVEL, d.miplevels - 1);
        }
        setup_parameters(&*tex, gl, target, g);
    });
    (env.free)(file as *mut c_void);
    glt
}

/// R_SaveTextureDDSFile: the size of the file, or -1 without a texture, -2 if the driver can't, -3 for one that is
/// not compressed if those are to be skipped, -4 if it is too big, -5 if the file couldn't be written.
///
/// # Safety
/// The texture manager is started; `glt` is NULL or a texture, `filename` a string.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_savedds(tex: *mut Textures, glt: *const GlTexture, filename: *const c_char, skipuncompressed: bool, hasalpha: bool) -> c_int {
    let env = (*tex).env();
    let Some(g) = glt.as_ref() else { return -1 };
    if bytes(*env.gl_version) == b"2.0.5885 WinXP Release" {
        return -2; // broken driver - crashes on reading internal format
    }
    let gl = &mut **env.gl;
    let Some(get_parameter) = gl.fns.get_tex_level_parameteriv else { return -2 };
    let target = target(g);
    gl.select_unit(0);
    (gl.bind_texture)(target, g.texnum as u32);
    let mut internalformat = 0;
    get_parameter(target, 0, GL_TEXTURE_INTERNAL_FORMAT, &mut internalformat);
    // if premultiplied alpha, say so in the DDS file
    let premultiplied = g.flags & TEXF_RGBMULTIPLYBYALPHA != 0;
    let (fourcc, bytesperblock) = match internalformat - GL_DXT1 {
        0 | 1 => (Some(b"DXT1"), 8),
        2 => (Some(if premultiplied { b"DXT2" } else { b"DXT3" }), 16),
        3 => (Some(if premultiplied { b"DXT4" } else { b"DXT5" }), 16),
        _ => (None, 0),
    };
    if fourcc.is_none() && skipuncompressed {
        // (as in the C, the texture stays bound although the engine doesn't know)
        return -3;
    }
    let oldbound = gl.bound(target as c_int) as u32;
    let Some((levels, numlevels, size)) = dds_layout(g.tilewidth, g.tileheight, g.flags & TEXF_MIPMAP != 0, bytesperblock) else {
        (gl.bind_texture)(target, oldbound);
        return -4;
    };
    let file = (env.alloc_temp)(size as usize) as *mut u8;
    dds_header(&mut *(file as *mut [u8; HEADER]), &levels[0], numlevels as c_int, fourcc, hasalpha);
    for (i, l) in levels[..numlevels].iter().enumerate() {
        let out = file.add(l.offset as usize) as *mut c_void;
        if bytesperblock != 0 {
            (gl.fns.get_compressed_tex_image)(target, i as c_int, out);
        } else {
            (gl.fns.get_tex_image)(target, i as c_int, GL_BGRA, GL_UNSIGNED_BYTE, out);
        }
    }
    (gl.bind_texture)(target, oldbound);
    let written = (env.write_file)(filename, file as *const c_void, size as i64);
    (env.free)(file as *mut c_void);
    if written != 0 { size } else { -5 }
}
