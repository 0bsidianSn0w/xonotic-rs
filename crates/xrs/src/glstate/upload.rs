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

//! From the pixels the engine has to the images GL gets: palettes, premultiplied alpha, scaling and mipmaps. Also
//! which part of a buffered texture has changed.
//!
//! The sizes and pixels may come from files a server made the client download. Nothing here reads past the input
//! length it is given: pixels that would come from behind it are 0.

use core::ffi::{c_int, c_void};

use super::textype::*;
use crate::image::pixels::xrs_image_copy8bit;
use crate::image::resample::{xrs_image_mipreduce32, xrs_image_resample32};

/// `xrs_texupload_t`
#[repr(C)]
pub struct Upload {
    /// Makes both buffers at least this big. What they held is lost if they were smaller.
    grow: unsafe extern "C" fn(c_int),
    /// glTexImage of a cubemap side (0 for others) and mipmap level; `pixels` may be NULL
    image: unsafe extern "C" fn(*mut GlTexture, side: c_int, level: c_int, width: c_int, height: c_int, depth: c_int, pixels: *const c_void),
    resizebuffer: *const *mut u8,
    colorconvertbuffer: *const *mut u8,
    /// r_lerpimages
    lerp: c_int,
}

/// red, green and blue times alpha / 256. In place if `out` is `inp`.
///
/// # Safety
/// Both valid for `pixels` pixels of 4 bytes, and the same or apart.
unsafe fn premultiply(inp: *const u8, out: *mut u8, pixels: usize) {
    #[allow(unused_mut)]
    let mut i = 0;
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::*;
        let zero = _mm_setzero_si128();
        let alphas = _mm_set1_epi32(0xff00_0000u32 as i32);
        let scaled = |v: __m128i| {
            let a = _mm_shufflehi_epi16::<0xff>(_mm_shufflelo_epi16::<0xff>(v));
            _mm_srli_epi16::<8>(_mm_mullo_epi16(v, a))
        };
        while i + 4 <= pixels {
            let v = _mm_loadu_si128(inp.add(i * 4) as *const __m128i);
            let rgb = _mm_packus_epi16(scaled(_mm_unpacklo_epi8(v, zero)), scaled(_mm_unpackhi_epi8(v, zero)));
            let r = _mm_or_si128(_mm_andnot_si128(alphas, rgb), _mm_and_si128(alphas, v));
            _mm_storeu_si128(out.add(i * 4) as *mut __m128i, r);
            i += 4;
        }
    }
    for i in i..pixels {
        let p = (inp.add(i * 4) as *const [u8; 4]).read();
        let mul = |c: u8| (c as u32 * p[3] as u32 >> 8) as u8;
        (out.add(i * 4) as *mut [u8; 4]).write([mul(p[0]), mul(p[1]), mul(p[2]), p[3]]);
    }
}

/// R_UploadFullTexture without the GL state around it: hands every image of the texture to `image`. `data` may be
/// NULL (undefined contents), else `datasize` bytes. False if the texture is too big for its sizes to be ints.
///
/// # Safety
/// `up` and `glt` are valid, with a palette of 256 colors if it is of that type. Not a 3D texture or cubemap that is
/// to be stretched.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_uploadfull(up: *const Upload, glt: *mut GlTexture, data: *const u8, datasize: usize) -> bool {
    let up = &*up;
    let g = &*glt;
    let tile = [g.tilewidth, g.tileheight, g.tiledepth].map(|s| s.max(1));
    let input = [g.inputwidth, g.inputheight, g.inputdepth];
    let mipmap = g.flags & TEXF_MIPMAP != 0;
    let is_cube = g.texturetype == GLTEXTURETYPE_CUBEMAP;
    let image = |side, level, size: [c_int; 3], pixels: *const u8| (up.image)(glt, side, level, size[0], size[1], size[2], pixels as *const c_void);

    if data.is_null() {
        // the C crashes on a mipmapped texture or cubemap without pixels
        for side in 0..if is_cube { 6 } else { 1 } {
            let (mut size, mut level) = (tile, 0);
            image(side, 0, size, data);
            while mipmap && size != [1; 3] {
                size = size.map(|s| (s >> 1).max(1));
                level += 1;
                image(side, level, size, data);
            }
        }
        return true;
    }

    // when picmip or maxsize is applied, scale up to a power of 2 multiple of the target size and then use the
    // mipmap reduction to get high quality supersampled results
    let mut start = [0; 3];
    for i in 0..3 {
        let mut s = tile[i] as i64;
        while s < input[i] as i64 {
            s <<= 1;
        }
        start[i] = s.min(c_int::MAX as i64) as c_int;
    }
    let [w, h, d] = start;
    if !xrs_tex_validsize(w, h, d, g.sides, g.bytesperpixel.max(4)) || !xrs_tex_validsize(input[0], input[1], input[2], g.sides, 4) {
        return false;
    }
    let count = |s: [c_int; 3]| s.iter().map(|&s| s as usize).product::<usize>();
    let sides = g.sides as usize;
    let inputbytes = (*g.textype).inputbytesperpixel as usize;

    let palette = (*g.textype).textype == TEXTYPE_PALETTE;
    let multiply = g.flags & TEXF_RGBMULTIPLYBYALPHA != 0;
    // everything that works on pixels takes them for 4 bytes
    let texels = count(input) * sides;
    let resized = start != tile || input != tile;
    let works = palette || multiply || mipmap || resized;
    let short = !palette && works && datasize < texels * 4;
    if works {
        // once for the largest step, as growing loses what is in the buffers
        (up.grow)(w * h * d * g.sides * g.bytesperpixel.max(4));
    }
    let (resize, convert) = (*up.resizebuffer, *up.colorconvertbuffer);
    let mut pixels = data;
    if palette {
        let have = texels.min(datasize);
        xrs_image_copy8bit(data, convert, have as c_int, g.palette);
        core::ptr::write_bytes(convert.add(have * 4), 0, (texels - have) * 4);
        pixels = convert;
    } else if short {
        core::ptr::copy_nonoverlapping(data, convert, datasize);
        core::ptr::write_bytes(convert.add(datasize), 0, texels * 4 - datasize);
        pixels = convert;
    }
    if multiply {
        premultiply(pixels, convert, texels);
        pixels = convert;
    }

    let mut size = start;
    let halve = |size: &mut [c_int; 3], pixels: &mut *const u8, target: [c_int; 3]| {
        let [w, h, d] = size;
        xrs_image_mipreduce32(*pixels, resize, w, h, d, target[0], target[1], target[2]);
        *pixels = resize;
    };
    let resample = |size: [c_int; 3], pixels: &mut *const u8| {
        if input != size {
            xrs_image_resample32(*pixels, input[0], input[1], input[2], resize, size[0], size[1], size[2], up.lerp);
            *pixels = resize;
        }
    };
    resample(size, &mut pixels);
    while size != tile {
        halve(&mut size, &mut pixels, tile);
    }

    let whole = pixels;
    for side in 0..if is_cube { 6 } else { 1 } {
        if is_cube {
            pixels = whole.add(side * count(input) * inputbytes);
            // As in the C, a mipmapped cubemap is only right on its first side: the others start at the 1x1 the side
            // before ended with.
            resample(size, &mut pixels);
        }
        image(side as c_int, 0, size, pixels);
        let mut level = 0;
        while mipmap && size != [1; 3] {
            halve(&mut size, &mut pixels, [1; 3]);
            level += 1;
            image(side as c_int, level, size, pixels);
        }
    }
    true
}

/// The palette case of R_SetupTexture for drivers that want RGBA: `palette` is BGRA.
///
/// # Safety
/// `data` holds `pixels` bytes, `out` 4 times as many, `palette` 256 colors.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_palettetorgba(data: *const u8, out: *mut u8, pixels: c_int, palette: *const u32) {
    let p = &*(palette as *const [[u8; 4]; 256]);
    let rgba = p.map(|[b, g, r, a]| u32::from_ne_bytes([r, g, b, a]));
    xrs_image_copy8bit(data, out, pixels, rgba.as_ptr());
}

/// whether a pixel of 4 bytes has an alpha below 255
pub(super) fn has_alpha(pixels: &[u8]) -> bool {
    const OPAQUE: u32 = 0xff00_0000;
    // no early out within a chunk, so that it vectorises
    pixels.as_chunks::<4>().0.chunks(64).any(|c| c.iter().fold(OPAQUE, |all, &p| all & u32::from_le_bytes(p)) != OPAQUE)
}

/// Whether one of `size` / 4 pixels has an alpha below 255.
///
/// # Safety
/// `data` holds `size` bytes, at least 1.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_hasalpha(data: *const u8, size: c_int) -> bool {
    has_alpha(core::slice::from_raw_parts(data, size.max(0) as usize))
}

/// Whether one of `size` pixels has a palette color with an alpha below 255.
///
/// # Safety
/// `data` holds `size` bytes, at least 1; `palette` 256 colors.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_hasalpha_palette(data: *const u8, size: c_int, palette: *const u32) -> bool {
    let transparent = (*(palette as *const [[u8; 4]; 256])).map(|c| c[3] < 255);
    // most palettes have no such color
    transparent.contains(&true) && core::slice::from_raw_parts(data, size.max(0) as usize).iter().any(|&i| transparent[i as usize])
}

/// The bookkeeping of R_UpdateTexture on a buffered 2D texture: copies the pixels into its buffer, and unless they
/// are to be uploaded at once (`combine` 0), notes what has changed. False if the region is not inside the texture.
///
/// # Safety
/// `glt` has a buffer of its tile size; `data` holds width * height of its pixels.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_tex_store(glt: *mut GlTexture, data: *const u8, x: c_int, y: c_int, z: c_int, width: c_int, height: c_int, depth: c_int, combine: c_int) -> bool {
    let g = &mut *glt;
    let tile = [g.tilewidth, g.tileheight, g.tiledepth];
    let inside = |min: c_int, size: c_int, tile: c_int| min >= 0 && size >= 0 && min as i64 + size as i64 <= tile as i64;
    if !inside(x, width, tile[0]) || !inside(y, height, tile[1]) || !inside(z, depth, tile[2]) {
        return false;
    }
    let bpp = g.bytesperpixel as usize;
    let (row, pitch) = (width as usize * bpp, g.tilewidth as usize * bpp);
    let out = g.bufferpixels.add(y as usize * pitch + x as usize * bpp);
    if row == pitch {
        core::ptr::copy_nonoverlapping(data, out, row * height as usize);
    } else {
        for j in 0..height as usize {
            core::ptr::copy_nonoverlapping(data.add(j * row), out.add(j * pitch), row);
        }
    }
    let (mins, maxs) = ([x, y, z], [x + width, y + height, z + depth]);
    match combine {
        0 => return true,
        1 if g.buffermodified => {
            for i in 0..3 {
                g.modified_mins[i] = g.modified_mins[i].min(mins[i]);
                g.modified_maxs[i] = g.modified_maxs[i].max(maxs[i]);
            }
        }
        1 => (g.modified_mins, g.modified_maxs) = (mins, maxs),
        // all of it
        _ => (g.modified_mins, g.modified_maxs) = ([0; 3], tile),
    }
    g.buffermodified = true;
    g.dirty = true;
    true
}

/// R_RealGetTexture's choice for a texture with changes in its buffer: takes them, and returns 0 for nothing to do,
/// 1 for a full upload (more than half the rows changed) and 2 for rows `rows[0]` to `rows[1]`.
///
/// # Safety
/// `glt` and `rows` are valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_takechanges(glt: *mut GlTexture, rows: *mut [c_int; 2]) -> c_int {
    let g = &mut *glt;
    let changed = g.buffermodified && !g.bufferpixels.is_null();
    *rows = [g.modified_mins[1], g.modified_maxs[1]];
    if changed {
        g.buffermodified = false;
    }
    (g.modified_mins, g.modified_maxs) = ([0; 3], [0; 3]);
    g.dirty = false;
    match changed {
        false => 0,
        true if (*rows)[1] - (*rows)[0] > g.tileheight / 2 => 1,
        true => 2,
    }
}
