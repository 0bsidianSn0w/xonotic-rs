// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_shared.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Mirrors of shader_t and q3shaderinfo_layer_t (engine/r_qshader.h; model_shared.c checks the layout). All-zero
//! bytes are valid values of both.

use crate::sys::{dpoffsetmapping_technique_t, dptransparentsortcategory_t, q3shaderinfo_deform_t, q3shaderinfo_layer_alphagen_t, q3shaderinfo_layer_rgbgen_t, q3shaderinfo_layer_tcgen_t, q3shaderinfo_layer_tcmod_t};
use core::ffi::{c_char, c_int};

pub const MAXLAYERS: usize = 8;
pub const PATHLENGTH: usize = 64;

pub const TEXTUREFLAG_TWOSIDED: c_int = 1;
pub const TEXTUREFLAG_NOPICMIP: c_int = 16;
pub const TEXTUREFLAG_POLYGONOFFSET: c_int = 32;
pub const TEXTUREFLAG_REFRACTION: c_int = 256;
pub const TEXTUREFLAG_REFLECTION: c_int = 512;
pub const TEXTUREFLAG_WATERSHADER: c_int = 1024;
pub const TEXTUREFLAG_CAMERA: c_int = 2048;
pub const TEXTUREFLAG_TRANSPARENTSORT: c_int = 4096;

pub const GL_ZERO: c_int = 0;
pub const GL_ONE: c_int = 1;
pub const GL_SRC_COLOR: c_int = 0x300;
pub const GL_ONE_MINUS_SRC_COLOR: c_int = 0x301;
pub const GL_SRC_ALPHA: c_int = 0x302;
pub const GL_ONE_MINUS_SRC_ALPHA: c_int = 0x303;
pub const GL_DST_ALPHA: c_int = 0x304;
pub const GL_ONE_MINUS_DST_ALPHA: c_int = 0x305;
pub const GL_DST_COLOR: c_int = 0x306;
pub const GL_ONE_MINUS_DST_COLOR: c_int = 0x307;

pub const TEXF_ALPHA: c_int = 1;
pub const TEXF_MIPMAP: c_int = 2;
pub const TEXF_CLAMP: c_int = 0x20;
pub const TEXF_PICMIP: c_int = 0x100;
pub const TEXF_COMPRESS: c_int = 0x200;
pub const TEXF_ISWORLD: c_int = 0x4000;
pub const TEXF_ISSPRITE: c_int = 0x8000;

/// Q3SURFACEPARM_* of engine/model_q3bsp.h
pub mod parm {
    pub const ALPHASHADOW: u32 = 1;
    pub const AREAPORTAL: u32 = 1 << 1;
    pub const CLUSTERPORTAL: u32 = 1 << 2;
    pub const DETAIL: u32 = 1 << 3;
    pub const DONOTENTER: u32 = 1 << 4;
    pub const FOG: u32 = 1 << 5;
    pub const LAVA: u32 = 1 << 6;
    pub const LIGHTFILTER: u32 = 1 << 7;
    pub const METALSTEPS: u32 = 1 << 8;
    pub const NODAMAGE: u32 = 1 << 9;
    pub const NODLIGHT: u32 = 1 << 10;
    pub const NODRAW: u32 = 1 << 11;
    pub const NODROP: u32 = 1 << 12;
    pub const NOIMPACT: u32 = 1 << 13;
    pub const NOLIGHTMAP: u32 = 1 << 14;
    pub const NOMARKS: u32 = 1 << 15;
    pub const NOMIPMAPS: u32 = 1 << 16;
    pub const NONSOLID: u32 = 1 << 17;
    pub const ORIGIN: u32 = 1 << 18;
    pub const PLAYERCLIP: u32 = 1 << 19;
    pub const SKY: u32 = 1 << 20;
    pub const SLICK: u32 = 1 << 21;
    pub const SLIME: u32 = 1 << 22;
    pub const STRUCTURAL: u32 = 1 << 23;
    pub const TRANS: u32 = 1 << 24;
    pub const WATER: u32 = 1 << 25;
    pub const POINTLIGHT: u32 = 1 << 26;
    pub const HINT: u32 = 1 << 27;
    pub const DUST: u32 = 1 << 28;
    pub const BOTCLIP: u32 = 1 << 29;
    pub const LIGHTGRID: u32 = 1 << 30;
    pub const ANTIPORTAL: u32 = 1 << 31;
}

/// q3shaderinfo_layer_t
#[repr(C)]
pub struct Layer {
    pub alphatest: c_int,
    pub clampmap: c_int,
    pub framerate: f32,
    pub numframes: c_int,
    pub dptexflags: c_int,
    /// `numframes` names, or null
    pub texturename: *mut *mut c_char,
    pub blendfunc: [c_int; 2],
    pub rgbgen: q3shaderinfo_layer_rgbgen_t,
    pub alphagen: q3shaderinfo_layer_alphagen_t,
    pub tcgen: q3shaderinfo_layer_tcgen_t,
    pub tcmods: [q3shaderinfo_layer_tcmod_t; 8],
}

/// shader_t
#[repr(C)]
pub struct Shader {
    pub name: [c_char; PATHLENGTH],
    pub surfaceparms: u32,
    pub surfaceflags: c_int,
    pub textureflags: c_int,
    pub numlayers: c_int,
    pub lighting: bool,
    pub vertexalpha: bool,
    pub textureblendalpha: bool,
    pub layers: [Layer; MAXLAYERS],
    pub skyboxname: [c_char; PATHLENGTH],
    pub deforms: [q3shaderinfo_deform_t; 4],
    pub dpnortlight: bool,
    pub dpshadow: bool,
    pub dpnoshadow: bool,
    pub dpmeshcollisions: bool,
    pub dpshaderkill: bool,
    pub dpreflectcube: [c_char; PATHLENGTH],
    pub reflectmin: f32,
    pub reflectmax: f32,
    pub refractfactor: f32,
    pub refractcolor4f: [f32; 4],
    pub reflectfactor: f32,
    pub reflectcolor4f: [f32; 4],
    pub r_water_wateralpha: f32,
    pub r_water_waterscroll: [f32; 2],
    pub offsetmapping: dpoffsetmapping_technique_t,
    pub offsetscale: f32,
    pub offsetbias: f32,
    pub biaspolygonoffset: f32,
    pub biaspolygonfactor: f32,
    pub transparentsort: dptransparentsortcategory_t,
    pub specularscalemod: f32,
    pub specularpowermod: f32,
    pub rtlightambient: f32,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Layer>() == 520 && offset_of!(Layer, texturename) == 24 && offset_of!(Layer, tcmods) == 132);
    assert!(size_of::<Shader>() == 4624 && offset_of!(Shader, layers) == 88 && offset_of!(Shader, skyboxname) == 4248);
};
