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

//! DDS files: what R_LoadTextureDDSFile does between reading the file and creating the texture, and the layout and
//! header R_SaveTextureDDSFile writes.
//!
//! A server can make a client load any file, so the header is not trusted: every access is inside the file. Where
//! the C would leave it, or divide by a size of 0, a comment says what happens instead.

use core::ffi::c_int;

use super::textype::*;
use super::upload::has_alpha;

const HEADER: usize = 128;
/// enough to get from any size to 1x1
const MAX_LEVELS: usize = 32;

/// `xrs_ddslevel_t`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DdsLevel {
    /// in the file
    offset: c_int,
    size: c_int,
    width: c_int,
    height: c_int,
}

/// `xrs_dds_t`
#[repr(C)]
pub struct Dds {
    // what is wanted
    /// TEXF_*, changed to what the texture has
    flags: c_int,
    /// levels to skip, for gl_picmip
    miplevel: c_int,
    /// r_texture_dds_load_alphamode, r_texture_dds_swdecode
    alphamode: c_int,
    swdecode: c_int,
    /// vid.support.ext_texture_compression_s3tc and ext_texture_srgb
    s3tc: bool,
    srgbsupported: bool,
    srgb: bool,
    wantavgcolor: bool,

    // what the file has
    /// XRS_DDS_*
    error: c_int,
    /// the fourcc's digit if it says the opposite of TEXF_RGBMULTIPLYBYALPHA, else 0
    unexpected: c_int,
    /// the average color was degraded by decoding without having skipped levels to make up for it
    degraded: bool,
    /// levels from the largest to 1x1 are all there
    mipcomplete: bool,
    textype: c_int,
    bytesperblock: c_int,
    /// size of the file, or what it would be after dropping the alpha blocks
    datasize: c_int,
    miplevels: c_int,
    width: c_int,
    height: c_int,
    avgcolor: [f32; 4],
    numlevels: c_int,
    levels: [DdsLevel; MAX_LEVELS],
}

const OK: c_int = 0;
const NOTDDS: c_int = 1;
const INVALID_BGRA: c_int = 2;
const INVALID_DXT1: c_int = 3;
const INVALID_DXT3: c_int = 4;
const INVALID_DXT5: c_int = 5;
const UNKNOWNFORMAT: c_int = 6;
const UNSUPPORTED: c_int = 7;

/// `BuffLittleLong`
fn little_long(b: &[u8], at: usize) -> c_int {
    b[at..].first_chunk().map_or(0, |&b| c_int::from_le_bytes(b))
}

/// bytes of an image in blocks of 4x4 pixels, or in pixels of 4 bytes if `bytesperblock` is 0
fn image_bytes(width: c_int, height: c_int, bytesperblock: usize) -> usize {
    let (w, h) = (width.max(0) as usize, height.max(0) as usize);
    if bytesperblock != 0 { w.div_ceil(4).saturating_mul(h.div_ceil(4)).saturating_mul(bytesperblock) } else { w.saturating_mul(h).saturating_mul(4) }
}

fn half(size: c_int) -> c_int {
    if size > 1 { size >> 1 } else { size }
}

/// whether a DXT1 block uses its transparent color: only a block with color 0 <= color 1 has one, as index 3
fn dxt1_transparent(b: &[u8; 8]) -> bool {
    let index = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    u16::from_le_bytes([b[0], b[1]]) <= u16::from_le_bytes([b[2], b[3]]) && index & (index << 1) & 0xAAAA_AAAA != 0
}

/// red, green and blue of both colors of a color block, summed
fn color_sums(b: &[u8; 8]) -> [u32; 3] {
    let c = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    [(c >> 11 & 0x1F) + (c >> 27 & 0x1F), (c >> 5 & 0x3F) + (c >> 21 & 0x3F), (c & 0x1F) + (c >> 16 & 0x1F)]
}

/// the 8 nibbles of the first 4 bytes of a DXT3 alpha block, summed
fn nibble_sum(b: &[u8]) -> u32 {
    b[..4].iter().map(|&b| (b & 15) as u32 + (b >> 4) as u32).sum()
}

/// alpha and color part of every whole block
fn blocks(data: &[u8], bytesperblock: usize) -> impl Iterator<Item = (&[u8], &[u8; 8])> {
    data.chunks_exact(bytesperblock).filter_map(|b| {
        let (alpha, color) = b.split_at(b.len() - 8);
        Some((alpha, color.first_chunk()?))
    })
}

/// The fake decoding for drivers without S3TC: one BGRA pixel per block, with the mean of the two colors. Works in
/// place, the pixels never overtake the blocks. Returns the size of the pixels.
fn decode(data: &mut [u8], textype: c_int, bytesperblock: usize) -> usize {
    let n = data.len() / bytesperblock;
    for i in 0..n {
        let Some((alpha, color)) = blocks(&data[i * bytesperblock..][..bytesperblock], bytesperblock).next() else { break };
        let [r, g, b] = color_sums(color).map(|s| s as f32);
        let a = match textype {
            TEXTYPE_DXT5 => ((alpha[0] as u32 + alpha[1] as u32) / 2) as u8,
            TEXTYPE_DXT3 => (nibble_sum(alpha) as f32 * (0.125f32 / 15.0 * 255.0)) as u8,
            _ => 255,
        };
        const FIVE: f32 = 0.5 / 31.0 * 255.0;
        const SIX: f32 = 0.5 / 63.0 * 255.0;
        data[i * 4..][..4].copy_from_slice(&[(b * FIVE) as u8, (g * SIX) as u8, (r * FIVE) as u8, a]);
    }
    n * 4
}

/// Average color of the first `mipsize` bytes (0 where the file ends before).
fn average_color(data: &[u8], textype: c_int, bytesperblock: usize, mipsize: usize) -> [f32; 4] {
    let data = &data[..mipsize.min(data.len())];
    let mut sum = [0.0f32; 4];
    if bytesperblock != 0 {
        for (alpha, color) in blocks(data, bytesperblock) {
            let c = color_sums(color);
            for i in 0..3 {
                sum[i] += c[i] as f32;
            }
            sum[3] += match textype {
                TEXTYPE_DXT5 => (alpha[0] as u32 + alpha[1] as u32) as f32 * (0.5f32 / 255.0),
                TEXTYPE_DXT3 => nibble_sum(alpha) as f32 * (0.125f32 / 15.0),
                _ => 1.0,
            };
        }
        let f = bytesperblock as f32 / mipsize as f32;
        return [sum[0] * ((0.5f32 / 31.0) * f), sum[1] * ((0.5f32 / 63.0) * f), sum[2] * ((0.5f32 / 31.0) * f), sum[3] * f];
    }
    // float sums of bytes are exact up to 2^24, so that far they can be integers
    let (exact, rest) = data.as_chunks::<4>().0.split_at((data.len() / 4).min((1 << 24) / 255));
    let mut ints = [0u32; 4];
    for p in exact {
        for i in 0..4 {
            ints[i] += p[i] as u32;
        }
    }
    let [b, g, r, a] = ints;
    sum = [r, g, b, a].map(|s| s as f32);
    for p in rest {
        for (s, i) in sum.iter_mut().zip([2, 1, 0, 3]) {
            *s += p[i] as f32;
        }
    }
    let f = (1.0f32 / 255.0) * 4.0 / mipsize as f32;
    sum.map(|s| s * f)
}

/// Converts the colors of DXT blocks from sRGB to linear, for drivers without sRGB textures.
fn linear_from_srgb(data: &mut [u8], bytesperblock: usize) {
    // floor(Image_LinearFloatFromsRGB(v * (255 / max)) * max + 0.5), as in image/pixels.rs
    fn table<const N: usize>() -> [u16; N] {
        let max = (N - 1) as f32;
        core::array::from_fn(|v| {
            let c = v as f32 * (255.0 / max) * (1.0f32 / 255.0);
            let l = if c <= 0.04045f32 { c * (1.0f32 / 12.92) } else { (((c + 0.055f32) * (1.0f32 / 1.055)) as f64).powf(2.4f32 as f64) as f32 };
            (l * max + 0.5).floor() as u16
        })
    }
    let (five, six) = (table::<32>(), table::<64>());
    let convert = |c: u16| five[(c >> 11) as usize] << 11 | six[(c >> 5 & 0x3F) as usize] << 5 | five[(c & 0x1F) as usize];
    for b in data.chunks_exact_mut(bytesperblock) {
        let Some(b) = b.last_chunk_mut::<8>() else { break };
        let (c0, c1) = (u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]]));
        let (mut new0, mut new1) = (convert(c0), convert(c1));
        // the order of the colors says how the block is to be read, so it has to stay
        if c0 > c1 {
            if new0 < new1 {
                (new0, new1) = (new1, new0);
                // not b[4]: the C lost it to a misplaced condition
                for i in &mut b[5..8] {
                    *i ^= 0x55;
                }
            } else if new0 == new1 {
                b[4..8].fill(0);
            }
        } else if new0 > new1 {
            (new0, new1) = (new1, new0);
            for i in &mut b[4..8] {
                *i ^= (!*i >> 1) & 0x55;
            }
        }
        b[..2].copy_from_slice(&new0.to_le_bytes());
        b[2..4].copy_from_slice(&new1.to_le_bytes());
    }
}

/// Reads the header of a file, and converts its pixels in place as `d` asks for. Returns an error, or OK.
fn load(d: &mut Dds, file: &mut [u8]) -> c_int {
    let filesize = file.len();
    // the header size field is compared as the unsigned number the C makes of it; a file has to fit an int
    if filesize <= HEADER || filesize > c_int::MAX as usize || !file.starts_with(b"DDS ") || filesize < little_long(file, 4) as u32 as usize || little_long(file, 76) != 32 {
        return NOTDDS;
    }
    let (header, data) = file.split_at_mut(HEADER);
    let format_flags = little_long(header, 80);
    let mut miplevels = if little_long(header, 108) & 0x40_0000 != 0 { little_long(header, 28) } else { 1 };
    let (width, height) = (little_long(header, 16), little_long(header, 12));
    // (the C divides by a size of 0, and takes two negative ones)
    let fits = |bytesperblock| width > 0 && height > 0 && image_bytes(width, height, bytesperblock) <= filesize - HEADER;

    // DDPF_ALPHAPIXELS
    if d.alphamode == 0 && format_flags & 1 == 0 {
        d.flags &= !TEXF_ALPHA;
    }
    let mut bytesperblock;
    let mut textype;
    let fourcc = &header[84..88];
    if format_flags & 0x40 != 0 && little_long(header, 88) == 32 {
        // very sloppy BGRA 32bit identification
        textype = TEXTYPE_BGRA;
        bytesperblock = 0;
        d.flags &= !TEXF_COMPRESS;
        if !fits(0) {
            return INVALID_BGRA;
        }
        if d.alphamode == 1 && d.flags & TEXF_ALPHA != 0 && !has_alpha(&data[..image_bytes(width, height, 0)]) {
            d.flags &= !TEXF_ALPHA;
        }
    } else if fourcc == b"DXT1" {
        textype = TEXTYPE_DXT1;
        bytesperblock = 8;
        if !fits(8) {
            return INVALID_DXT1;
        }
        if d.flags & TEXF_ALPHA != 0 {
            // opaque or not?
            let transparent = match d.alphamode {
                1 => data[..image_bytes(width, height, 8)].as_chunks::<8>().0.iter().any(dxt1_transparent),
                mode => mode == 0,
            };
            if transparent {
                textype = TEXTYPE_DXT1A;
            } else {
                d.flags &= !TEXF_ALPHA;
            }
        }
    } else if let [b'D', b'X', b'T', digit @ b'2'..=b'5'] = *fourcc {
        // DXT2 and DXT4 are DXT3 and DXT5 with premultiplied alpha
        let premultiplied = digit % 2 == 0;
        if premultiplied != (d.flags & TEXF_RGBMULTIPLYBYALPHA != 0) {
            d.unexpected = (digit - b'0') as c_int;
        }
        let invalid;
        (textype, invalid) = if digit <= b'3' { (TEXTYPE_DXT3, INVALID_DXT3) } else { (TEXTYPE_DXT5, INVALID_DXT5) };
        bytesperblock = 16;
        if !fits(16) {
            return invalid;
        }
    } else {
        return UNKNOWNFORMAT;
    }

    // when requesting a non-alpha texture and we have DXT3/5, convert to DXT1
    let mut datasize = data.len();
    if d.flags & TEXF_ALPHA == 0 && bytesperblock == 16 {
        textype = TEXTYPE_DXT1;
        bytesperblock = 8;
        for i in 0..datasize / 16 {
            data.copy_within(i * 16 + 8..i * 16 + 16, i * 8);
        }
        datasize /= 2;
    }
    d.datasize = (datasize + HEADER) as c_int;
    let mut data = &mut data[..datasize];

    let mut swdecode = false;
    if bytesperblock != 0 {
        if !d.s3tc && d.swdecode < 1 {
            return UNSUPPORTED;
        }
        swdecode = !d.s3tc || d.swdecode > 1;
    }
    let mut skip = d.miplevel;
    if swdecode {
        // this is quarter res, so do not scale down more than we have to
        skip = skip.wrapping_sub(2);
        d.degraded = skip < 0;
    }

    // this is where we apply gl_picmip; a file may have fewer levels than it says, then nothing is left
    let (mut width, mut height) = (width, height);
    let mut offset = 0;
    while skip >= 1 && miplevels >= 1 && (width > 1 || height > 1) {
        offset += image_bytes(width, height, bytesperblock);
        (width, height) = (half(width), half(height));
        miplevels -= 1;
        skip -= 1;
    }
    offset = offset.min(data.len());
    data = &mut data[offset..];

    if swdecode {
        let size = decode(data, textype, bytesperblock);
        data = &mut data[..size];
        textype = TEXTYPE_BGRA;
        bytesperblock = 0;
        (width, height) = ((width + 3) / 4, (height + 3) / 4);
    }
    if d.wantavgcolor {
        d.avgcolor = average_color(data, textype, bytesperblock, image_bytes(width, height, bytesperblock));
    }
    // BGRA images are never converted (the C only asks for RGBA, which is no DDS type)
    if d.srgb && bytesperblock != 0 {
        if d.srgbsupported {
            textype += SRGB_OFFSET_DXT;
        } else {
            linear_from_srgb(data, bytesperblock);
        }
    }

    // when not requesting mipmaps, do not load them
    if d.flags & TEXF_MIPMAP == 0 {
        miplevels = 0;
    }
    if miplevels >= 1 {
        d.flags |= TEXF_MIPMAP;
    } else {
        d.flags &= !TEXF_MIPMAP;
    }
    (d.textype, d.bytesperblock, d.miplevels, d.width, d.height) = (textype, bytesperblock as c_int, miplevels, width, height);

    // the level count of the file does not include the largest one
    let mut at = 0;
    while d.numlevels <= miplevels && (d.numlevels as usize) < MAX_LEVELS {
        let size = image_bytes(width, height, bytesperblock);
        if at + size > data.len() {
            break;
        }
        d.levels[d.numlevels as usize] = DdsLevel { offset: (HEADER + offset + at) as c_int, size: size as c_int, width, height };
        d.numlevels += 1;
        at += size;
        if width <= 1 && height <= 1 {
            d.mipcomplete = true;
            break;
        }
        (width, height) = (half(width), half(height));
    }
    OK
}

/// The part of R_LoadTextureDDSFile that works on the file: fills in the rest of `d`, and converts the pixels in
/// `file` to what is to be uploaded.
///
/// # Safety
/// `d` is valid; `file` holds `filesize` bytes, which may be changed.
#[no_mangle]
pub unsafe extern "C" fn xrs_dds_load(d: *mut Dds, file: *mut u8, filesize: i64) {
    let d = &mut *d;
    (d.unexpected, d.degraded, d.mipcomplete, d.numlevels) = (0, false, false, 0);
    d.avgcolor = [0.0; 4];
    d.error = load(d, core::slice::from_raw_parts_mut(file, filesize.max(0) as usize));
}

/// Where R_SaveTextureDDSFile puts the levels of a texture: fills in up to 16 levels, sets their number, and returns
/// the size of the file (-1: too big).
///
/// # Safety
/// `levels` holds 16, `numlevels` is valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_dds_layout(width: c_int, height: c_int, mipmap: bool, bytesperblock: c_int, levels: *mut [DdsLevel; 16], numlevels: *mut c_int) -> c_int {
    let (mut width, mut height) = (width, height);
    let mut offset = HEADER;
    *numlevels = 0;
    for l in &mut *levels {
        let size = image_bytes(width, height, bytesperblock as usize);
        if offset + size > c_int::MAX as usize {
            return -1;
        }
        *l = DdsLevel { offset: offset as c_int, size: size as c_int, width, height };
        offset += size;
        *numlevels += 1;
        if !mipmap || (width <= 1 && height <= 1) {
            break;
        }
        (width, height) = ((width >> 1).max(1), (height >> 1).max(1));
    }
    offset as c_int
}

/// The header R_SaveTextureDDSFile writes. `fourcc` is NULL for BGRA.
///
/// # Safety
/// `dds` holds 128 bytes, all 0; `first` is the largest level; `fourcc` is NULL or 4 characters.
#[no_mangle]
pub unsafe extern "C" fn xrs_dds_header(dds: *mut [u8; HEADER], first: *const DdsLevel, numlevels: c_int, fourcc: *const [u8; 4], hasalpha: bool) {
    let (dds, first) = (&mut *dds, &*first);
    let mut put = |at: usize, v: c_int| dds[at..at + 4].copy_from_slice(&v.to_le_bytes());
    // DDSD_CAPS | DDSD_HEIGHT | DDSD_WIDTH | DDSD_PIXELFORMAT | DDSD_MIPMAPCOUNT, and DDSD_LINEARSIZE or DDSD_PITCH
    put(8, 0x21007 | if fourcc.is_null() { 0x8 } else { 0x80000 });
    put(4, 124); // http://msdn.microsoft.com/en-us/library/bb943982%28v=vs.85%29.aspx says so
    put(12, first.height);
    put(16, first.width);
    put(20, if fourcc.is_null() { first.width.wrapping_mul(4) } else { first.size });
    put(28, numlevels);
    put(76, 32); // format size
    // DDPF_RGB or DDPF_FOURCC, DDPF_ALPHAPIXELS
    put(80, if fourcc.is_null() { 0x40 } else { 0x4 } | hasalpha as c_int);
    put(108, 0x401008); // DDSCAPS_TEXTURE | DDSCAPS_MIPMAP | DDSCAPS_COMPLEX
    if fourcc.is_null() {
        put(88, 32); // bits per pixel
        for at in [94, 97, 100, 107] {
            dds[at] = 255; // bgra byte order masks
        }
    } else {
        dds[84..88].copy_from_slice(&*fourcc);
    }
    dds[..4].copy_from_slice(b"DDS ");
}
