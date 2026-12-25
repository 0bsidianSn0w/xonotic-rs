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

//! Texture formats, the size a texture gets, filters, and the lists of textures in a pool.

use core::ffi::{c_char, c_int, c_void, CStr};

use crate::v4::c_int as float_to_int;

pub(crate) const TEXF_ALPHA: c_int = 0x1;
pub(crate) const TEXF_MIPMAP: c_int = 0x2;
pub(crate) const TEXF_RGBMULTIPLYBYALPHA: c_int = 0x4;
pub(crate) const TEXF_CLAMP: c_int = 0x20;
pub(crate) const TEXF_FORCENEAREST: c_int = 0x40;
pub(crate) const TEXF_FORCELINEAR: c_int = 0x80;
pub(crate) const TEXF_PICMIP: c_int = 0x100;
pub(crate) const TEXF_COMPRESS: c_int = 0x200;
pub(crate) const TEXF_ALLOWUPDATES: c_int = 0x2000;
pub(crate) const TEXF_RENDERTARGET: c_int = 0x10000;
/// GLTEXF_DYNAMIC
pub(crate) const TEXF_DYNAMIC: c_int = 0x80000;
const TEXF_ISWORLD: c_int = 0x4000;
const TEXF_ISSPRITE: c_int = 0x8000;

// textype_t
pub(crate) const TEXTYPE_PALETTE: c_int = 1;
pub(crate) const TEXTYPE_RGBA: c_int = 2;
pub(crate) const TEXTYPE_BGRA: c_int = 3;
pub(crate) const TEXTYPE_ALPHA: c_int = 4;
pub(crate) const TEXTYPE_DXT1: c_int = 5;
pub(crate) const TEXTYPE_DXT1A: c_int = 6;
pub(crate) const TEXTYPE_DXT3: c_int = 7;
pub(crate) const TEXTYPE_DXT5: c_int = 8;
/// from a linear type to its sRGB twin (PALETTE to DXT5; ALPHA has none, so those behind it are one closer)
pub(crate) const SRGB_OFFSET_COLOR: c_int = 9;
pub(crate) const SRGB_OFFSET_DXT: c_int = 8;
pub(crate) const TEXTYPE_SRGB_PALETTE: c_int = TEXTYPE_PALETTE + SRGB_OFFSET_COLOR;
pub(crate) const TEXTYPE_SRGB_RGBA: c_int = TEXTYPE_RGBA + SRGB_OFFSET_COLOR;
pub(crate) const TEXTYPE_SRGB_BGRA: c_int = TEXTYPE_BGRA + SRGB_OFFSET_COLOR;
pub(crate) const TEXTYPE_SRGB_DXT1: c_int = TEXTYPE_DXT1 + SRGB_OFFSET_DXT;
pub(crate) const TEXTYPE_SRGB_DXT5: c_int = TEXTYPE_DXT5 + SRGB_OFFSET_DXT;
pub(crate) const TEXTYPE_COLORBUFFER: c_int = 17;
const TEXTYPE_COLORBUFFER16F: c_int = 18;
pub(crate) const TEXTYPE_COLORBUFFER32F: c_int = 19;
const TEXTYPE_DEPTHBUFFER16: c_int = 20;
const TEXTYPE_DEPTHBUFFER24: c_int = 21;
pub(crate) const TEXTYPE_DEPTHBUFFER24STENCIL8: c_int = 22;
pub(crate) const TEXTYPE_SHADOWMAP16_COMP: c_int = 23;
pub(crate) const TEXTYPE_SHADOWMAP16_RAW: c_int = 24;
pub(crate) const TEXTYPE_SHADOWMAP24_COMP: c_int = 25;
pub(crate) const TEXTYPE_SHADOWMAP24_RAW: c_int = 26;

const GL_DEPTH_COMPONENT16: c_int = 0x81A5;
const GL_DEPTH_COMPONENT24: c_int = 0x81A6;
const GL_DEPTH24_STENCIL8: c_int = 0x88F0;
const GL_DEPTH_COMPONENT: c_int = 0x1902;
const GL_DEPTH_STENCIL: c_int = 0x84F9;
const GL_UNSIGNED_BYTE: c_int = 0x1401;
const GL_UNSIGNED_SHORT: c_int = 0x1403;
const GL_UNSIGNED_INT: c_int = 0x1405;
const GL_UNSIGNED_INT_24_8: c_int = 0x84FA;
const GL_FLOAT: c_int = 0x1406;
const GL_HALF_FLOAT: c_int = 0x140B;
const GL_ALPHA: c_int = 0x1906;
const GL_RGB: c_int = 0x1907;
const GL_RGBA: c_int = 0x1908;
const GL_BGRA: c_int = 0x80E1;
const GL_RGBA16F: c_int = 0x881A;
const GL_RGBA32F: c_int = 0x8814;
const GL_SRGB: c_int = 0x8C40;
const GL_SRGB_ALPHA: c_int = 0x8C42;
/// GL_COMPRESSED_RGB_S3TC_DXT1_EXT; RGBA_DXT1, DXT3 and DXT5 follow
pub(crate) const GL_DXT1: c_int = 0x83F0;
pub(crate) const GL_DXT5: c_int = 0x83F3;
/// GL_COMPRESSED_SRGB_S3TC_DXT1_EXT, in the same order
const GL_SRGB_DXT1: c_int = 0x8C4C;
const GL_SRGB_DXT5: c_int = 0x8C4F;

pub(crate) const GL_NEAREST: c_int = 0x2600;
pub(crate) const GL_LINEAR: c_int = 0x2601;
pub(crate) const GL_NEAREST_MIPMAP_NEAREST: c_int = 0x2700;
pub(crate) const GL_LINEAR_MIPMAP_NEAREST: c_int = 0x2701;
pub(crate) const GL_NEAREST_MIPMAP_LINEAR: c_int = 0x2702;
pub(crate) const GL_LINEAR_MIPMAP_LINEAR: c_int = 0x2703;

/// `textypeinfo_t`
#[repr(C)]
pub struct TexTypeInfo {
    pub(crate) name: *const c_char,
    pub(crate) textype: c_int,
    pub(crate) inputbytesperpixel: c_int,
    pub(crate) internalbytesperpixel: c_int,
    pub(crate) glinternalbytesperpixel: f32,
    pub(crate) glinternalformat: c_int,
    pub(crate) glformat: c_int,
    pub(crate) gltype: c_int,
}

// SAFETY: immutable, the name is a literal
unsafe impl Sync for TexTypeInfo {}

#[allow(clippy::too_many_arguments)]
const fn info(name: &'static CStr, textype: c_int, inputbytesperpixel: c_int, internalbytesperpixel: c_int, glinternalbytesperpixel: f32, glinternalformat: c_int, glformat: c_int, gltype: c_int) -> TexTypeInfo {
    TexTypeInfo { name: name.as_ptr(), textype, inputbytesperpixel, internalbytesperpixel, glinternalbytesperpixel, glinternalformat, glformat, gltype }
}

/// the types with one format each
static FIXED: [TexTypeInfo; 11] = [
    info(c"shadowmap16_comp", TEXTYPE_SHADOWMAP16_COMP, 2, 2, 2.0, GL_DEPTH_COMPONENT16, GL_DEPTH_COMPONENT, GL_UNSIGNED_SHORT),
    info(c"shadowmap16_raw", TEXTYPE_SHADOWMAP16_RAW, 2, 2, 2.0, GL_DEPTH_COMPONENT16, GL_DEPTH_COMPONENT, GL_UNSIGNED_SHORT),
    info(c"shadowmap24_comp", TEXTYPE_SHADOWMAP24_COMP, 4, 4, 4.0, GL_DEPTH_COMPONENT24, GL_DEPTH_COMPONENT, GL_UNSIGNED_INT),
    info(c"shadowmap24_raw", TEXTYPE_SHADOWMAP24_RAW, 4, 4, 4.0, GL_DEPTH_COMPONENT24, GL_DEPTH_COMPONENT, GL_UNSIGNED_INT),
    info(c"depth16", TEXTYPE_DEPTHBUFFER16, 2, 2, 2.0, GL_DEPTH_COMPONENT16, GL_DEPTH_COMPONENT, GL_UNSIGNED_SHORT),
    info(c"depth24", TEXTYPE_DEPTHBUFFER24, 4, 4, 4.0, GL_DEPTH_COMPONENT24, GL_DEPTH_COMPONENT, GL_UNSIGNED_INT),
    info(c"depth24stencil8", TEXTYPE_DEPTHBUFFER24STENCIL8, 4, 4, 4.0, GL_DEPTH24_STENCIL8, GL_DEPTH_STENCIL, GL_UNSIGNED_INT_24_8),
    info(c"colorbuffer", TEXTYPE_COLORBUFFER, 4, 4, 4.0, GL_RGBA, GL_BGRA, GL_UNSIGNED_BYTE),
    info(c"colorbuffer16f", TEXTYPE_COLORBUFFER16F, 8, 8, 8.0, GL_RGBA16F, GL_RGBA, GL_HALF_FLOAT),
    info(c"colorbuffer32f", TEXTYPE_COLORBUFFER32F, 16, 16, 16.0, GL_RGBA32F, GL_RGBA, GL_FLOAT),
    info(c"alpha", TEXTYPE_ALPHA, 1, 4, 4.0, GL_ALPHA, GL_ALPHA, GL_UNSIGNED_BYTE),
];

/// 8 bit colors, compressed by the driver or not: by flags (1 alpha, 2 compress), linear and sRGB. sRGB textures
/// keep the linear type.
const fn colors(textype: c_int, glformat: c_int, names: [&'static CStr; 8]) -> [TexTypeInfo; 8] {
    const B: c_int = GL_UNSIGNED_BYTE;
    [
        info(names[0], textype, 4, 4, 4.0, GL_RGB, glformat, B),
        info(names[1], textype, 4, 4, 4.0, GL_RGBA, glformat, B),
        info(names[2], textype, 4, 4, 0.5, GL_DXT1, glformat, B),
        info(names[3], textype, 4, 4, 1.0, GL_DXT5, glformat, B),
        info(names[4], textype, 4, 4, 4.0, GL_SRGB, glformat, B),
        info(names[5], textype, 4, 4, 4.0, GL_SRGB_ALPHA, glformat, B),
        info(names[6], textype, 4, 4, 0.5, GL_SRGB_DXT1, glformat, B),
        info(names[7], textype, 4, 4, 1.0, GL_SRGB_DXT5, glformat, B),
    ]
}

static RGBA: [TexTypeInfo; 8] = colors(
    TEXTYPE_RGBA,
    GL_RGBA,
    [c"rgba", c"rgba_alpha", c"rgba_compress", c"rgba_alpha_compress", c"sRGB_rgba", c"sRGB_rgba_alpha", c"sRGB_rgba_compress", c"sRGB_rgba_alpha_compress"],
);
static BGRA: [TexTypeInfo; 8] = colors(
    TEXTYPE_BGRA,
    GL_BGRA,
    [c"bgra", c"bgra_alpha", c"bgra_compress", c"bgra_alpha_compress", c"sRGB_bgra", c"sRGB_bgra_alpha", c"sRGB_bgra_compress", c"sRGB_bgra_alpha_compress"],
);
/// by alpha, linear and sRGB
static PALETTE: [TexTypeInfo; 4] = [
    info(c"palette", TEXTYPE_PALETTE, 1, 4, 4.0, GL_RGB, GL_BGRA, GL_UNSIGNED_BYTE),
    info(c"palette_alpha", TEXTYPE_PALETTE, 1, 4, 4.0, GL_RGBA, GL_BGRA, GL_UNSIGNED_BYTE),
    info(c"sRGB_palette", TEXTYPE_PALETTE, 1, 4, 4.0, GL_SRGB, GL_BGRA, GL_UNSIGNED_BYTE),
    info(c"sRGB_palette_alpha", TEXTYPE_PALETTE, 1, 4, 4.0, GL_SRGB_ALPHA, GL_BGRA, GL_UNSIGNED_BYTE),
];
/// already compressed, linear and sRGB
static DXT: [TexTypeInfo; 8] = [
    info(c"dxt1", TEXTYPE_DXT1, 4, 0, 0.5, GL_DXT1, 0, 0),
    info(c"dxt1a", TEXTYPE_DXT1A, 4, 0, 0.5, GL_DXT1 + 1, 0, 0),
    info(c"dxt3", TEXTYPE_DXT3, 4, 0, 1.0, GL_DXT1 + 2, 0, 0),
    info(c"dxt5", TEXTYPE_DXT5, 4, 0, 1.0, GL_DXT5, 0, 0),
    info(c"sRGB_dxt1", TEXTYPE_DXT1, 4, 0, 0.5, GL_SRGB_DXT1, 0, 0),
    info(c"sRGB_dxt1a", TEXTYPE_DXT1A, 4, 0, 0.5, GL_SRGB_DXT1 + 1, 0, 0),
    info(c"sRGB_dxt3", TEXTYPE_DXT3, 4, 0, 1.0, GL_SRGB_DXT1 + 2, 0, 0),
    info(c"sRGB_dxt5", TEXTYPE_DXT5, 4, 0, 1.0, GL_SRGB_DXT5, 0, 0),
];

/// R_GetTexTypeInfo; None for a type that has no format
pub(crate) fn tex_type_info(textype: c_int, flags: c_int, s3tc: bool) -> Option<&'static TexTypeInfo> {
    let alpha = (flags & TEXF_ALPHA != 0) as usize;
    let srgb = (TEXTYPE_SRGB_PALETTE..=TEXTYPE_SRGB_DXT5).contains(&textype) as usize;
    let color = alpha | ((flags & TEXF_COMPRESS != 0 && s3tc) as usize) << 1 | srgb << 2;
    let linear = match textype {
        TEXTYPE_SRGB_PALETTE..=TEXTYPE_SRGB_BGRA => textype - SRGB_OFFSET_COLOR,
        TEXTYPE_SRGB_DXT1..=TEXTYPE_SRGB_DXT5 => textype - SRGB_OFFSET_DXT,
        t => t,
    };
    match linear {
        TEXTYPE_PALETTE => Some(&PALETTE[alpha | srgb << 1]),
        TEXTYPE_RGBA => Some(&RGBA[color]),
        TEXTYPE_BGRA => Some(&BGRA[color]),
        TEXTYPE_DXT1..=TEXTYPE_DXT5 => Some(&DXT[(linear - TEXTYPE_DXT1) as usize | srgb << 2]),
        t => FIXED.iter().find(|i| i.textype == t),
    }
}

/// `gltexture_t`
#[repr(C)]
pub struct GlTexture {
    // as in rtexture_t
    pub(crate) texnum: c_int,
    pub(crate) renderbuffernum: c_int,
    pub(crate) dirty: bool,
    pub(crate) glisdepthstencil: bool,
    pub(crate) gltexturetypeenum: c_int,

    /// for a dynamic texture: brings it up to date
    pub(crate) updatecallback: Option<unsafe extern "C" fn(*mut GlTexture, *mut c_void)>,
    pub(crate) updatecallback_data: *mut c_void,

    /// copy of the texture for deferred updates, tile size, or NULL
    pub(crate) bufferpixels: *mut u8,
    /// what of it was not uploaded yet
    pub(crate) modified_mins: [c_int; 3],
    pub(crate) modified_maxs: [c_int; 3],
    pub(crate) buffermodified: bool,

    pub(crate) pool: *mut TexPool,
    pub(crate) chain: *mut GlTexture,
    pub(crate) identifier: [c_char; 160],
    pub(crate) inputwidth: c_int,
    pub(crate) inputheight: c_int,
    pub(crate) inputdepth: c_int,
    pub(crate) inputtexels: *mut u8,
    pub(crate) inputdatasize: c_int,
    pub(crate) flags: c_int,
    pub(crate) miplevel: c_int,
    pub(crate) textype: *const TexTypeInfo,
    pub(crate) texturetype: c_int,
    pub(crate) palette: *const u32,
    /// size in GL, after gl_picmip and gl_max_size
    pub(crate) tilewidth: c_int,
    pub(crate) tileheight: c_int,
    pub(crate) tiledepth: c_int,
    pub(crate) sides: c_int,
    pub(crate) miplevels: c_int,
    pub(crate) bytesperpixel: c_int,
    pub(crate) glformat: c_int,
    pub(crate) glinternalformat: c_int,
    pub(crate) gltype: c_int,

    /// what points to this texture in the pool's list, so that it can be unlinked without a walk
    pub(crate) link: *mut *mut GlTexture,
    /// whether these are set in GL: minification and magnification filter, anisotropy (0: not set)
    pub(crate) paramsknown: bool,
    pub(crate) params: [c_int; 3],
}

/// `gltexturepool_t`
#[repr(C)]
pub struct TexPool {
    pub(crate) sentinel: u32,
    pub(crate) textures: *mut GlTexture,
    pub(crate) next: *mut TexPool,
}

/// GLTEXTURETYPE_*
pub(crate) const GLTEXTURETYPE_2D: c_int = 0;
pub(crate) const GLTEXTURETYPE_3D: c_int = 1;
pub(crate) const GLTEXTURETYPE_CUBEMAP: c_int = 2;

/// Adds a texture to the front of a pool's list.
///
/// # Safety
/// `head` is the list of a pool that outlives the texture; `glt` is in no list.
pub(crate) unsafe fn tex_link(head: *mut *mut GlTexture, glt: *mut GlTexture) {
    let next = *head;
    (*glt).chain = next;
    (*glt).link = head;
    if !next.is_null() {
        (*next).link = &raw mut (*glt).chain;
    }
    *head = glt;
}

/// Takes a texture out of its pool's list; false if it is in none.
///
/// # Safety
/// `glt` is valid, and linked by `tex_link` or not at all.
pub(crate) unsafe fn tex_unlink(glt: *mut GlTexture) -> bool {
    let link = core::mem::replace(&mut (*glt).link, core::ptr::null_mut());
    if link.is_null() || *link != glt {
        return false;
    }
    let next = (*glt).chain;
    *link = next;
    if !next.is_null() {
        (*next).link = link;
    }
    true
}

/// `xrs_texlimits_t`: where these settings are
#[repr(C)]
pub struct TexLimits {
    /// largest size of 2D, 3D and cubemap textures
    maxsize: [*const c_int; 3],
    gl_max_size: *const c_int,
}

/// GL_Texture_CalcImageSize: width, height, depth and number of mipmap levels in GL
///
/// # Safety
/// The settings are valid.
pub(crate) unsafe fn image_size(l: &TexLimits, texturetype: c_int, flags: c_int, miplevel: c_int, size: [c_int; 3]) -> [c_int; 4] {
    // a renderbuffer has its textype there; it counts as 2D
    let kind = if matches!(texturetype, GLTEXTURETYPE_3D | GLTEXTURETYPE_CUBEMAP) { texturetype } else { GLTEXTURETYPE_2D };
    let (mut maxsize, mut picmip) = (*l.maxsize[kind as usize], 0);
    if kind == GLTEXTURETYPE_2D && flags & TEXF_PICMIP != 0 {
        maxsize = if *l.gl_max_size >= 1 { maxsize.min(*l.gl_max_size) } else { 1 };
        picmip = miplevel;
    }
    let size = size.map(|s| s.wrapping_shr(picmip as u32).min(maxsize));
    let mut miplevels = 1;
    if flags & TEXF_MIPMAP != 0 {
        let extent = size[0].max(size[1]).max(size[2]);
        // (the C never returns if all are negative)
        miplevels += extent.max(1).ilog2() as c_int;
    }
    [size[0].max(1), size[1].max(1), size[2].max(1), miplevels]
}

/// R_CalcTexelDataSize: about how much video memory a texture takes
///
/// # Safety
/// All valid.
pub(crate) unsafe fn tex_texeldatasize(l: &TexLimits, g: &GlTexture) -> c_int {
    let [mut w, mut h, mut d, _] = image_size(l, g.texturetype, g.flags, g.miplevel, [g.inputwidth, g.inputheight, g.inputdepth]);
    let texels = |w: c_int, h: c_int, d: c_int| w.wrapping_mul(h).wrapping_mul(d);
    let mut size = texels(w, h, d);
    if g.flags & TEXF_MIPMAP != 0 {
        while w > 1 || h > 1 || d > 1 {
            [w, h, d] = [w, h, d].map(|s| (s >> 1).max(1));
            size = size.wrapping_add(texels(w, h, d));
        }
    }
    float_to_int(size as f32 * (*g.textype).glinternalbytesperpixel).wrapping_mul(g.sides)
}

/// Whether width * height * depth * sides * bytesperpixel is a size to work with: no negative factor, and the
/// product an int. (0 is left to the caller.)
pub(crate) fn tex_validsize(width: c_int, height: c_int, depth: c_int, sides: c_int, bytesperpixel: c_int) -> bool {
    [width, height, depth, sides, bytesperpixel].into_iter().try_fold(1, |n: c_int, f| if f < 0 { None } else { n.checked_mul(f) }).is_some()
}

/// `xrs_texpicmip_t`: where the cvars of these names are
#[repr(C)]
pub struct Picmip {
    gl_picmip: *const c_int,
    r_picmipworld: *const c_int,
    gl_picmip_world: *const c_int,
    r_picmipsprites: *const c_int,
    gl_picmip_sprites: *const c_int,
    gl_picmip_other: *const c_int,
}

/// R_PicmipForFlags
///
/// # Safety
/// `p` is valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_tex_picmip(p: *const Picmip, flags: c_int) -> c_int {
    let p = &*p;
    if flags & TEXF_PICMIP == 0 {
        return 0;
    }
    let (on, extra) = if flags & TEXF_ISWORLD != 0 {
        (*p.r_picmipworld != 0, *p.gl_picmip_world)
    } else if flags & TEXF_ISSPRITE != 0 {
        (*p.r_picmipsprites != 0, *p.gl_picmip_sprites)
    } else {
        (true, *p.gl_picmip_other)
    };
    if on { (*p.gl_picmip).wrapping_add(extra).max(0) } else { 0 }
}

/// The filter part of GL_SetupTextureParameters: GL_TEXTURE_MIN_FILTER and GL_TEXTURE_MAG_FILTER of a texture with
/// these flags, from gl_texturemode's settings
pub(crate) fn tex_filters(flags: c_int, force: bool, min: c_int, mag: c_int) -> [c_int; 2] {
    let mipmap = flags & TEXF_MIPMAP != 0;
    if !force && flags & TEXF_FORCENEAREST != 0 {
        [if mipmap { GL_NEAREST_MIPMAP_NEAREST } else { GL_NEAREST }, GL_NEAREST]
    } else if !force && flags & TEXF_FORCELINEAR != 0 {
        let between = matches!(min, GL_NEAREST_MIPMAP_LINEAR | GL_LINEAR_MIPMAP_LINEAR);
        let min = if !mipmap {
            GL_LINEAR
        } else if between {
            GL_LINEAR_MIPMAP_LINEAR
        } else {
            GL_LINEAR_MIPMAP_NEAREST
        };
        [min, GL_LINEAR]
    } else {
        [if mipmap { min } else { mag }, mag]
    }
}
