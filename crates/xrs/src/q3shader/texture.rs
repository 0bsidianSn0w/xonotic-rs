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

//! Mod_LoadTextureFromQ3Shader: the material a shader describes. Textures and passes are made by the engine, in the
//! C's order.

use super::types::*;
use super::{copy_str, text};
use crate::sys::{dpoffsetmapping_technique_s::*, dptransparentsort_category_e::*, q3alphagen_e::*, q3rgbgen_e::*};
use crate::sys::{rtexture_s, skinframe_s, texture_shaderpass_t, texture_t, Con_DPrintf, Con_Printf};
use core::ffi::{c_char, c_int, c_void};
use core::ptr::{addr_of_mut, null_mut};

/// MATERIALFLAG_* of engine/model_brush.h
mod flag {
    use core::ffi::c_int;
    pub const MESHCOLLISIONS: c_int = 1;
    pub const ALPHA: c_int = 2;
    pub const ADD: c_int = 4;
    pub const FULLBRIGHT: c_int = 0x20;
    pub const WALL: c_int = 0x40;
    pub const SKY: c_int = 0x80;
    pub const NODRAW: c_int = 0x200;
    pub const ALPHATEST: c_int = 0x800;
    pub const BLENDED: c_int = 0x1000;
    pub const CUSTOMBLEND: c_int = 0x2000;
    pub const NOSHADOW: c_int = 0x4000;
    pub const NOCULLFACE: c_int = 0x10000;
    pub const WATERSHADER: c_int = 0x40000;
    pub const REFRACTION: c_int = 0x80000;
    pub const REFLECTION: c_int = 0x100000;
    pub const CAMERA: c_int = 0x2000000;
    pub const NORTLIGHT: c_int = 0x4000000;
    pub const ALPHAGEN_VERTEX: c_int = 0x8000000;
    pub const VERTEXCOLOR: c_int = 0x20000000;
}

/// SUPERCONTENTS_* of engine/bspfile.h
mod contents {
    use core::ffi::c_int;
    pub const SOLID: c_int = 1;
    pub const WATER: c_int = 2;
    pub const SLIME: c_int = 4;
    pub const LAVA: c_int = 8;
    pub const SKY: c_int = 0x10;
    pub const NODROP: c_int = 0x80;
    pub const PLAYERCLIP: c_int = 0x100;
    pub const MONSTERCLIP: c_int = 0x200;
    pub const DONOTENTER: c_int = 0x400;
    pub const BOTCLIP: c_int = 0x800;
    pub const OPAQUE: c_int = 0x1000;
}

/// Q3SURFACEFLAG_* of engine/model_q3bsp.h that a surfaceparm sets
const SURFACEFLAG_SKY: c_int = 4;
const SURFACEFLAG_NODRAW: c_int = 128;
const SURFACEFLAGS: [(u32, c_int); 15] = [
    (parm::ALPHASHADOW, 65536),
    (parm::LIGHTFILTER, 32768),
    (parm::METALSTEPS, 4096),
    (parm::NODAMAGE, 1),
    (parm::NODLIGHT, 131072),
    (parm::NODRAW, SURFACEFLAG_NODRAW),
    (parm::NOIMPACT, 16),
    (parm::NOLIGHTMAP, 1024),
    (parm::NOMARKS, 32),
    (parm::NONSOLID, 16384),
    (parm::SKY, SURFACEFLAG_SKY),
    (parm::SLICK, 2),
    (parm::POINTLIGHT, 2048),
    (parm::HINT, 256),
    (parm::DUST, 262144),
];

/// Mod_LoadTextureFromQ3Shader's arguments, the engine functions it uses and the variables it reads
/// (xrs_q3texture_t in model_shared.c).
#[repr(C)]
pub struct Args {
    pub mempool: *mut c_void,
    pub modelname: *const c_char,
    /// its name is already set
    pub texture: *mut texture_t,
    pub name: *const c_char,
    /// what Mod_LookupQ3Shader found, or null
    pub shader: *mut Shader,
    /// loadmodel->brush.skybox, or null
    pub skybox: *mut [c_char; 128],
    /// Mod_CreateShaderPass
    pub createpass: unsafe extern "C" fn(mempool: *mut c_void, skinframe: *mut skinframe_s) -> *mut texture_shaderpass_t,
    /// Mod_CreateShaderPassFromQ3ShaderLayer
    pub createpassfromlayer: unsafe extern "C" fn(mempool: *mut c_void, modelname: *const c_char, layer: *mut Layer, layerindex: c_int, texflags: c_int, texturename: *const c_char) -> *mut texture_shaderpass_t,
    /// R_SkinFrame_LoadExternal
    pub loadexternal: unsafe extern "C" fn(name: *const c_char, textureflags: c_int, complain: bool, fallbacknotexture: bool) -> *mut skinframe_s,
    /// R_SkinFrame_LoadMissing
    pub loadmissing: unsafe extern "C" fn() -> *mut skinframe_s,
    /// R_GetCubemap
    pub getcubemap: unsafe extern "C" fn(basename: *const c_char) -> *mut rtexture_s,
    /// Mod_Q2BSP_SuperContentsFromNativeContents
    pub q2supercontents: unsafe extern "C" fn(nativecontents: c_int) -> c_int,
    pub defaulttexflags: c_int,
    pub defaultmaterialflags: c_int,
    /// the cvars mod_noshader_default_offsetmapping and mod_q3shader_default_refractive_index
    pub noshader_offsetmapping: f32,
    pub refractive_index: f32,
    pub warnmissing: bool,
    pub fallback: bool,
    /// cls.state == ca_dedicated
    pub dedicated: bool,
    /// developer_loading and developer_extra
    pub loading: bool,
    pub extra: bool,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Args>() == 120 && core::mem::offset_of!(Args, extra) == 116);

/// Which layers of a shader are what.
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub material: usize,
    /// layer 0 is a terrain background
    pub background: bool,
    /// layers 0..endpre go before the material, firstpost.. after it
    pub endpre: usize,
    pub firstpost: usize,
    /// the material is the vertex colored layer
    pub vertexcolor: bool,
}

/// Here be dragons: finds the material in a stack of quake3 layers.
///
/// # Safety
/// The layers' texture names are valid.
pub unsafe fn plan(layers: &[Layer]) -> Plan {
    let last = |f: &dyn Fn(&Layer) -> bool| layers.iter().rposition(f);
    // SAFETY: texturename has at least one name if it isn't null
    let lightmap = last(&|l| !l.texturename.is_null() && unsafe { core::ffi::CStr::from_ptr(*l.texturename) }.to_bytes().eq_ignore_ascii_case(b"$lightmap"));
    let mut p = Plan { material: 0, background: false, endpre: 0, firstpost: 1, vertexcolor: false };
    if let [a, b, ..] = layers {
        let opaque = |l: &Layer| l.blendfunc == [GL_ONE, GL_ZERO];
        if b.alphagen.alphagen == Q3ALPHAGEN_VERTEX && opaque(a) && a.alphatest == 0 && (b.blendfunc == [GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA] || (opaque(b) && b.alphatest != 0)) {
            // terrain blend or certain other effects involving alphatest over a regular layer; it may be vertex lit
            // (both layers are rgbGen vertex) or lightmapped (the third layer is the lightmap)
            p.background = true;
            p.material = 1;
            p.firstpost = lightmap.map_or(2, |l| l + 1);
            return p;
        }
    }
    if let Some(l) = lightmap {
        if l == 0 {
            // ordinary texture but with $lightmap before diffuse
            p.material = 1;
            p.firstpost = 2;
        } else {
            // ordinary texture - we don't properly apply lighting to the prelayers, but oh well...
            p.material = l - 1;
            p.endpre = l - 1;
            p.firstpost = l + 1;
        }
    } else if let Some(l) = last(&|l| l.rgbgen.rgbgen == Q3RGBGEN_VERTEX) {
        // map models with baked lighting
        p = Plan { material: l, background: false, endpre: l, firstpost: l + 1, vertexcolor: true };
    } else if let Some(l) = last(&|l| l.rgbgen.rgbgen == Q3RGBGEN_LIGHTINGDIFFUSE) {
        // entity models with dynamic lighting; player models often have specular as a pass after diffuse, which isn't
        // used (it would have to be melded into the skinframe)
        p.material = l;
        p.endpre = l;
        p.firstpost = last(&|l| l.alphagen.alphagen == Q3ALPHAGEN_LIGHTINGSPECULAR).unwrap_or(l) + 1;
    }
    // else special effects shaders: the first is the primary layer and everything else post
    p
}

impl Args {
    /// The passes of a shader with layers.
    unsafe fn passes(&self, texture: *mut texture_t, shader: *mut Shader) {
        let count = ((*shader).numlayers as usize).min(MAXLAYERS);
        let plan = plan(&(&(*shader).layers)[..count]);
        // special case for rgbgen vertex if MATERIALFLAG_VERTEXCOLOR is expected on this material
        if plan.vertexcolor && self.defaultmaterialflags & flag::VERTEXCOLOR != 0 {
            (*texture).basematerialflags |= flag::VERTEXCOLOR | flag::ALPHAGEN_VERTEX;
        }
        // allow disabling of picmip or compression by defaulttexflags
        let mask = !(TEXF_PICMIP | TEXF_COMPRESS) | self.defaulttexflags;
        let or = self.defaulttexflags & (TEXF_ISWORLD | TEXF_ISSPRITE);
        let name = (*texture).name.as_ptr();
        // A specular layer before the last diffuse one makes layers both pre and post: up to 15 passes, which the C
        // writes over the texture's following fields. There is room for 8.
        let background = plan.background.then_some(0);
        let order = [plan.material].into_iter().chain(background).chain(0..plan.endpre).chain(plan.firstpost..count);
        let mut index = 0;
        for i in order.take(MAXLAYERS) {
            let layer = addr_of_mut!((*shader).layers[i]);
            // FIXME: with a specular layer we should pass its texture name to R_SkinFrame_LoadExternal instead of the
            // assumed name for the _gloss texture
            (*texture).shaderpasses[index] = (self.createpassfromlayer)(self.mempool, self.modelname, layer, i as c_int, ((*layer).dptexflags & mask) | or, name);
            index += 1;
        }
        (*texture).materialshaderpass = (*texture).shaderpasses[0];
        if plan.background {
            (*texture).backgroundshaderpass = (*texture).shaderpasses[1];
        }
        let start = 1 + plan.background as u8;
        (*texture).startpreshaderpass = start;
        (*texture).endpreshaderpass = start + plan.endpre as u8;
        // the C sets the start twice and never the end
        (*texture).startpostshaderpass = index as u8;
    }

    unsafe fn from_shader(&self, texture: *mut texture_t, shader: *mut Shader) {
        let t = &mut *texture;
        let s = &*shader;
        let has = |p: u32| s.surfaceparms & p != 0;
        if self.loading {
            Con_Printf(c"%s: loaded shader for %s\n".as_ptr(), self.modelname, self.name);
        }

        let mut flags;
        if has(parm::SKY) {
            flags = flag::SKY;
            if s.skyboxname[0] != 0 && !self.skybox.is_null() {
                // quake3 seems to append a _ to the skybox name, so this must do so as well
                let name = text(&s.skyboxname);
                copy_str(&mut *self.skybox, name);
                copy_str(&mut (&mut *self.skybox)[name.len()..], b"_");
            }
        } else if t.surfaceflags & SURFACEFLAG_NODRAW != 0 || s.numlayers == 0 {
            flags = flag::NODRAW | flag::NOSHADOW;
        } else {
            flags = flag::WALL;
        }
        if s.layers[0].alphatest != 0 {
            flags |= flag::ALPHATEST | flag::NOSHADOW;
        }
        for (f, set) in [
            (TEXTUREFLAG_TWOSIDED, flag::NOSHADOW | flag::NOCULLFACE),
            (TEXTUREFLAG_REFRACTION, flag::REFRACTION),
            (TEXTUREFLAG_REFLECTION, flag::REFLECTION),
            (TEXTUREFLAG_WATERSHADER, flag::WATERSHADER),
            (TEXTUREFLAG_CAMERA, flag::CAMERA),
        ] {
            if s.textureflags & f != 0 {
                flags |= set;
            }
        }
        if s.textureflags & TEXTUREFLAG_POLYGONOFFSET != 0 {
            t.biaspolygonoffset += s.biaspolygonoffset;
            t.biaspolygonfactor += s.biaspolygonfactor;
        }
        t.customblendfunc = [GL_ONE, GL_ZERO];
        t.transparentsort = s.transparentsort;
        if s.numlayers > 0 {
            t.customblendfunc = s.layers[0].blendfunc;
            // Q3 shader blendfuncs actually used in the game are listed in model_shared.c; if not opaque, figure out
            // what blendfunc to use
            flags |= match s.layers[0].blendfunc {
                [GL_ONE, GL_ZERO] => 0,
                [GL_ONE | GL_SRC_ALPHA, GL_ONE] => flag::ADD | flag::BLENDED | flag::NOSHADOW,
                [GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA] => flag::ALPHA | flag::BLENDED | flag::NOSHADOW,
                _ => flag::CUSTOMBLEND | flag::FULLBRIGHT | flag::BLENDED | flag::NOSHADOW,
            };
        }
        if !s.lighting {
            flags |= flag::FULLBRIGHT;
        }
        t.basematerialflags = flags;
        if s.numlayers > 0 {
            self.passes(texture, shader);
        }
        let t = &mut *texture;
        let s = &*shader;

        if s.dpshadow {
            t.basematerialflags &= !flag::NOSHADOW;
        }
        if s.dpnoshadow {
            t.basematerialflags |= flag::NOSHADOW;
        }
        if s.dpnortlight {
            t.basematerialflags |= flag::NORTLIGHT;
        }
        if s.vertexalpha {
            t.basematerialflags |= flag::ALPHAGEN_VERTEX;
        }
        t.deforms = s.deforms;
        t.reflectmin = s.reflectmin;
        t.reflectmax = s.reflectmax;
        t.refractfactor = s.refractfactor;
        t.refractcolor4f = s.refractcolor4f;
        t.reflectfactor = s.reflectfactor;
        t.reflectcolor4f = s.reflectcolor4f;
        t.r_water_wateralpha = s.r_water_wateralpha;
        t.r_water_waterscroll = s.r_water_waterscroll;
        t.offsetmapping = s.offsetmapping;
        t.offsetscale = s.offsetscale;
        t.offsetbias = s.offsetbias;
        t.specularscalemod = s.specularscalemod;
        t.specularpowermod = s.specularpowermod;
        t.rtlightambient = s.rtlightambient;
        t.refractive_index = self.refractive_index;
        if s.dpreflectcube[0] != 0 {
            t.reflectcubetexture = (self.getcubemap)(s.dpreflectcube.as_ptr());
        }
        t.supercontents = supercontents(s.surfaceparms);
        t.surfaceflags = s.surfaceflags;
        for (p, f) in SURFACEFLAGS {
            if has(p) {
                t.surfaceflags |= f;
            }
        }
        if s.dpmeshcollisions {
            t.basematerialflags |= flag::MESHCOLLISIONS;
        }
        if s.dpshaderkill && self.extra {
            Con_DPrintf(c"^1%s:^7 killing shader ^3\"%s\" because of cvar\n".as_ptr(), self.modelname, self.name);
        }
    }

    /// A texture without a shader. Returns whether it could be loaded.
    unsafe fn from_image(&self, texture: *mut texture_t) -> bool {
        let t = &mut *texture;
        if self.extra {
            Con_DPrintf(c"^1%s:^7 No shader found for texture ^3\"%s\"\n".as_ptr(), self.modelname, t.name.as_ptr());
        }
        (t.basematerialflags, t.supercontents) = if t.surfaceflags & SURFACEFLAG_NODRAW != 0 {
            (flag::NODRAW | flag::NOSHADOW, contents::SOLID)
        } else if t.surfaceflags & SURFACEFLAG_SKY != 0 {
            (flag::SKY, contents::SKY)
        } else {
            (self.defaultmaterialflags, contents::SOLID | contents::OPAQUE)
        };
        if self.dedicated {
            t.materialshaderpass = null_mut();
            return false;
        }
        let skinframe = (self.loadexternal)(t.name.as_ptr(), self.defaulttexflags, false, self.fallback);
        if skinframe.is_null() {
            if self.warnmissing {
                Con_Printf(c"^1%s:^7 could not load texture ^3\"%s\"\n".as_ptr(), self.modelname, t.name.as_ptr());
            }
            return false;
        }
        t.shaderpasses[0] = (self.createpass)(self.mempool, skinframe);
        t.materialshaderpass = t.shaderpasses[0];
        if (*(*t.materialshaderpass).skinframes[0]).hasalpha {
            t.basematerialflags |= flag::ALPHA | flag::BLENDED | flag::NOSHADOW;
        }
        if t.q2contents != 0 {
            t.supercontents = (self.q2supercontents)(t.q2contents);
        }
        true
    }
}

/// The default supercontents of a shader (on q3bsp this is overridden by the q3bsp loader). In the C's order: each of
/// the first group replaces what came before, the second adds.
pub fn supercontents(surfaceparms: u32) -> c_int {
    let has = |p: u32| surfaceparms & p != 0;
    let mut c = contents::SOLID | contents::OPAQUE;
    for (p, v) in [
        (parm::LAVA, contents::LAVA),
        (parm::SLIME, contents::SLIME),
        (parm::WATER, contents::WATER),
        (parm::NONSOLID, 0),
        (parm::PLAYERCLIP, contents::PLAYERCLIP),
        (parm::BOTCLIP, contents::MONSTERCLIP),
        (parm::SKY, contents::SKY),
    ] {
        if has(p) {
            c = v;
        }
    }
    if has(parm::NONSOLID) {
        c &= !contents::SOLID;
    }
    for (p, v) in [
        (parm::DONOTENTER, contents::DONOTENTER),
        (parm::LAVA, contents::LAVA),
        (parm::NODROP, contents::NODROP),
        (parm::PLAYERCLIP, contents::PLAYERCLIP),
        (parm::SKY, contents::SKY),
        (parm::SLIME, contents::SLIME),
        (parm::WATER, contents::WATER),
        (parm::BOTCLIP, contents::BOTCLIP | contents::MONSTERCLIP),
    ] {
        if has(p) {
            c |= v;
        }
    }
    c
}

/// Mod_LoadTextureFromQ3Shader behind the lookup of the shader. Returns false if a texture without a shader could not
/// be loaded.
///
/// # Safety
/// All pointers in `a` are valid (those that may be null say so), strings NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_mod_loadtexturefromq3shader(a: &Args) -> bool {
    let texture = a.texture;
    let t = &mut *texture;
    t.basealpha = 1.0;
    // unless later loaded from the shader
    t.offsetmapping = if a.noshader_offsetmapping != 0.0 { OFFSETMAPPING_DEFAULT } else { OFFSETMAPPING_OFF };
    t.offsetscale = 1.0;
    t.offsetbias = 0.0;
    t.specularscalemod = 1.0;
    t.specularpowermod = 1.0;
    t.rtlightambient = 0.0;
    t.transparentsort = TRANSPARENTSORT_DISTANCE;
    // WHEN ADDING DEFAULTS HERE, REMEMBER TO PUT DEFAULTS IN ALL LOADERS
    // JUST GREP FOR "specularscalemod = 1".

    let mut success = true;
    if !a.shader.is_null() {
        a.from_shader(texture, a.shader);
    } else {
        match text(&t.name) {
            b"noshader" | b"" => {
                if a.extra {
                    Con_DPrintf(c"^1%s:^7 using fallback noshader material for ^3\"%s\"\n".as_ptr(), a.modelname, a.name);
                }
                t.basematerialflags = a.defaultmaterialflags;
                t.supercontents = contents::SOLID | contents::OPAQUE;
            }
            b"common/nodraw" | b"textures/common/nodraw" => {
                if a.extra {
                    Con_DPrintf(c"^1%s:^7 using fallback nodraw material for ^3\"%s\"\n".as_ptr(), a.modelname, a.name);
                }
                t.basematerialflags = flag::NODRAW | flag::NOSHADOW;
                t.supercontents = contents::SOLID;
            }
            _ => success = a.from_image(texture),
        }
    }

    // init the animation variables
    let t = &mut *texture;
    t.currentframe = texture;
    t.currentmaterialflags = t.basematerialflags;
    if t.materialshaderpass.is_null() {
        t.shaderpasses[0] = (a.createpass)(a.mempool, (a.loadmissing)());
        t.materialshaderpass = t.shaderpasses[0];
    }
    let material = t.materialshaderpass;
    if (*material).skinframes[0].is_null() {
        (*material).skinframes[0] = (a.loadmissing)();
    }
    t.currentskinframe = (*material).skinframes[0];
    t.backgroundcurrentskinframe = if t.backgroundshaderpass.is_null() { null_mut() } else { (*t.backgroundshaderpass).skinframes[0] };
    success
}
