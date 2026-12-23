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

//! The parser of Mod_LoadQ3Shaders. Every line is cut into parameters of at most 63 characters, then handled by its
//! first one. The C tests each line against a long chain of strcasecmp; here the keyword is lowercased once and
//! matched by length and content. The parameters stay from line to line as in the C, where a few keywords look at
//! parameters that their line may not have (dpreflectcube, wave functions); before any line had them they are
//! uninitialized stack in the C and empty here.

use super::number::parse_double;
use super::table::Table;
use super::types::*;
use super::{copy_str, strlcpy, Reader};
use crate::sys::{dpoffsetmapping_technique_s::*, dptransparentsort_category_e::*, q3alphagen_e::*, q3deform_e::*, q3rgbgen_e::*, q3tcgen_e::*, q3tcmod_e::*};
use crate::sys::{q3shaderinfo_layer_tcmod_t, Con_DPrintf, Con_Printf};
use core::ffi::{c_char, c_int, c_long, c_uint, CStr};
use core::ptr::{addr_of_mut, null_mut};

/// TEXTURE_MAXFRAMES
const MAXFRAMES: usize = 64;
/// parameters kept of a line
const MAXPARMS: usize = MAXFRAMES + 4;
/// custom surfaceparms kept of custinfoparms.txt
const MAXCUSTOM: usize = 256;
const FUNC: &CStr = c"Mod_LoadQ3Shaders";

extern "C" {
    fn atoi(s: *const c_char) -> c_int;
    fn strtol(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_long;
    fn Con_DPrint(msg: *const c_char);
}

/// What the parser needs from the engine (xrs_q3shaders_config_t in model_shared.c).
#[repr(C)]
pub struct Config {
    pub table: *mut Table,
    /// com_token and com_token_len
    pub token: *mut c_char,
    pub token_len: *mut c_uint,
    /// Cvar_VariableValue(&cvars_all, name, ~0)
    pub cvar: unsafe extern "C" fn(name: *const c_char) -> f32,
    // the cvars mod_q3shader_*
    pub default_offsetmapping: f32,
    pub default_offsetmapping_scale: f32,
    pub default_offsetmapping_bias: f32,
    pub default_polygonoffset: f32,
    pub default_polygonfactor: f32,
    pub force_addalpha: c_int,
    pub force_terrain_alphaflag: c_int,
    /// developer_insane
    pub insane: c_int,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<Config>() == 64 && core::mem::offset_of!(Config, insane) == 60);

/// a parameter, and its length
#[derive(Clone, Copy)]
struct Parm {
    text: [c_char; PATHLENGTH],
    len: usize,
}

/// Mod_LoadQ3Shaders' variables that live longer than one file: zeroed memory of xrs_q3shaders_parsersize() bytes
pub struct Parser {
    parms: [Parm; MAXPARMS],
    numparms: usize,
    custom: [Parm; MAXCUSTOM],
    customflags: [c_int; MAXCUSTOM],
    numcustom: usize,
    /// where layers go that don't fit into the shader
    dummy: Layer,
}

type Lower = [u8; PATHLENGTH];

impl Parser {
    #[inline(always)]
    fn parm(&self, i: usize) -> &[u8] {
        let p = &self.parms[i];
        // SAFETY: len < PATHLENGTH, c_char is a byte
        unsafe { core::slice::from_raw_parts(p.text.as_ptr() as *const u8, p.len) }
    }
    fn cstr(&self, i: usize) -> *const c_char {
        self.parms[i].text.as_ptr()
    }
    /// atof of a parameter, still a double
    #[inline(always)]
    fn double(&self, i: usize) -> f64 {
        // SAFETY: parameters are NUL-terminated
        unsafe { parse_double(self.parms[i].text.as_ptr()) }
    }
    #[inline(always)]
    fn float(&self, i: usize) -> f32 {
        self.double(i) as f32
    }
    /// a parameter in lower case
    #[inline(always)]
    fn lower<'a>(&self, i: usize, buf: &'a mut Lower) -> &'a [u8] {
        let p = &self.parms[i];
        // all 64 at once is quicker than as many as there are
        for (d, s) in buf.iter_mut().zip(&p.text) {
            *d = (*s as u8).to_ascii_lowercase();
        }
        &buf[..p.len]
    }
    /// The parameters from `first` on, as many as the line has and `out` holds.
    #[inline(always)]
    fn floats(&self, first: usize, out: &mut [f32]) {
        for (i, o) in (first..self.numparms).zip(out) {
            *o = self.float(i);
        }
    }

    /// Reads the parameters of a line, from the current token to the line end or the closing brace (one of which is
    /// the token then, unless the text ended).
    #[inline(always)]
    unsafe fn line(&mut self, r: &mut Reader) {
        self.numparms = 0;
        let mut j = 0;
        while !r.is(b'\n') && !r.is(b'}') {
            if j < MAXPARMS {
                let t = r.token();
                let p = &mut self.parms[j];
                p.len = if j == 0 && t.len() >= 3 && t[..3].eq_ignore_ascii_case(b"dp_") {
                    // remap dp_water to dpwater, dp_reflect to dpreflect, etc.
                    let rest = &t[3..t.len().min(PATHLENGTH)];
                    let rest = &rest[..rest.len().min(PATHLENGTH - 3)];
                    p.text[0] = b'd' as c_char;
                    p.text[1] = b'p' as c_char;
                    copy_str(&mut p.text[2..], rest);
                    rest.len() + 2
                } else {
                    strlcpy(&mut p.text, t, FUNC, line!())
                };
                j += 1;
                self.numparms = j;
            }
            if !r.word_or_line() {
                break;
            }
        }
    }

    /// what developer_insane prints of a line
    unsafe fn print_line(&self) {
        for i in 0..self.numparms {
            Con_DPrintf(c" %s".as_ptr(), self.cstr(i));
        }
        Con_DPrint(c"\n".as_ptr());
    }

    /// Mod_LoadQ3Shaders_EnumerateWaveFunc of a parameter
    unsafe fn wavefunc(&self, i: usize) -> c_int {
        let mut buf = [0; PATHLENGTH];
        let mut s = self.lower(i, &mut buf);
        let mut offset = 0;
        // stuff like "user1sin", always user<n>func
        if s.starts_with(b"user") {
            // a signed char: anything above ASCII is negative
            let n = s.get(4).map_or(0, |&c| (c as i8 as c_int - '0' as c_int).clamp(0, 9));
            offset = (n + 1) << 8;
            s = &s[5.min(s.len())..];
        }
        offset
            | match s {
                b"sin" => 4,
                b"square" => 5,
                b"triangle" => 6,
                b"sawtooth" => 3,
                b"inversesawtooth" => 1,
                b"noise" => 2,
                b"none" => 0,
                _ => {
                    let skipped = self.parms[i].len - s.len();
                    Con_DPrintf(c"Mod_LoadQ3Shaders: unknown wavefunc %s\n".as_ptr(), self.cstr(i).add(skipped));
                    0
                }
            }
    }

    /// scripts/custinfoparms.txt: names and values of custom surfaceparms
    unsafe fn custinfoparms(&mut self, r: &mut Reader) {
        if !r.word() || !r.is(b'{') {
            Con_DPrintf(c"scripts/custinfoparms.txt: contentflags section parsing error - expected \"{\", found \"%s\"\n".as_ptr(), r.token_ptr());
            return;
        }
        while r.word() && !r.is(b'}') {}
        // custom surfaceflags section
        if !r.word() || !r.is(b'{') {
            Con_DPrintf(c"scripts/custinfoparms.txt: surfaceflags section parsing error - expected \"{\", found \"%s\"\n".as_ptr(), r.token_ptr());
            return;
        }
        while r.word() && !r.is(b'}') {
            if self.numcustom >= MAXCUSTOM {
                Con_Printf(c"scripts/custinfoparms.txt: surfaceflags section parsing error - max 256 surfaceflags exceeded\n".as_ptr());
                break;
            }
            let name = &mut self.custom[self.numcustom];
            // a name longer than a parameter can never match one
            name.len = r.token().len();
            if name.len < PATHLENGTH {
                copy_str(&mut name.text, r.token());
            }
            self.customflags[self.numcustom] = if r.word() { strtol(r.token_ptr(), null_mut(), 0) as c_int } else { 0 };
            self.numcustom += 1;
        }
    }

    /// The bit of a surfaceparm (0 for one that is known but not kept), or None.
    fn surfaceparm(name: &[u8]) -> Option<u32> {
        Some(match name {
            b"alphashadow" => parm::ALPHASHADOW,
            b"areaportal" => parm::AREAPORTAL,
            b"botclip" => parm::BOTCLIP,
            b"clusterportal" => parm::CLUSTERPORTAL,
            b"detail" => parm::DETAIL,
            b"donotenter" => parm::DONOTENTER,
            b"dust" => parm::DUST,
            b"hint" => parm::HINT,
            b"fog" => parm::FOG,
            b"lava" => parm::LAVA,
            b"lightfilter" => parm::LIGHTFILTER,
            b"lightgrid" => parm::LIGHTGRID,
            b"metalsteps" => parm::METALSTEPS,
            b"nodamage" => parm::NODAMAGE,
            b"nodlight" => parm::NODLIGHT,
            b"nodraw" => parm::NODRAW,
            b"nodrop" => parm::NODROP,
            b"noimpact" => parm::NOIMPACT,
            b"nolightmap" => parm::NOLIGHTMAP,
            b"nomarks" => parm::NOMARKS,
            b"nomipmaps" => parm::NOMIPMAPS,
            b"nonsolid" => parm::NONSOLID,
            b"origin" => parm::ORIGIN,
            b"playerclip" => parm::PLAYERCLIP,
            b"sky" => parm::SKY,
            b"slick" => parm::SLICK,
            b"slime" => parm::SLIME,
            b"structural" => parm::STRUCTURAL,
            b"trans" => parm::TRANS,
            b"water" => parm::WATER,
            b"pointlight" => parm::POINTLIGHT,
            b"antiportal" => parm::ANTIPORTAL,
            b"skip" => 0,
            _ => return None,
        })
    }

    /// A line of a shader outside its layers.
    unsafe fn shader_line(&self, cfg: &Config, shader: &mut Shader, filename: *const c_char) {
        let n = self.numparms;
        let (mut key, mut buf) = ([0; PATHLENGTH], [0; PATHLENGTH]);
        match self.lower(0, &mut key) {
            b"surfaceparm" if n >= 2 => {
                let name = self.lower(1, &mut buf);
                if let Some(bit) = Self::surfaceparm(name) {
                    shader.surfaceparms |= bit;
                } else if let Some(j) = (0..self.numcustom).find(|&j| {
                    let c = &self.custom[j];
                    c.len == name.len() && c.text.iter().zip(name).all(|(&a, &b)| (a as u8).to_ascii_lowercase() == b)
                }) {
                    shader.surfaceflags |= self.customflags[j];
                } else {
                    Con_DPrintf(c"%s parsing warning: unknown surfaceparm \"%s\"\n".as_ptr(), filename, self.cstr(1));
                }
            }
            b"dpshadow" => shader.dpshadow = true,
            b"dpnoshadow" => shader.dpnoshadow = true,
            b"dpnortlight" => shader.dpnortlight = true,
            b"dpreflectcube" => copy_str(&mut shader.dpreflectcube, self.parm(1)),
            b"dpmeshcollisions" => shader.dpmeshcollisions = true,
            k @ (b"dpshaderkillifcvarzero" | b"dpnoshaderkillifcvarzero") if n >= 2 => {
                if (cfg.cvar)(self.cstr(1)) == 0.0 {
                    shader.dpshaderkill = k[2] == b's';
                }
            }
            k @ (b"dpshaderkillifcvar" | b"dpnoshaderkillifcvar") if n >= 2 => {
                let holds = if n == 2 {
                    (cfg.cvar)(self.cstr(1)) != 0.0
                } else {
                    let op = self.parm(2);
                    if n < 4 || !matches!(op, b"==" | b"!=" | b">" | b"<" | b">=" | b"<=") {
                        Con_DPrintf(c"%s parsing warning: unknown dpshaderkillifcvar op \"%s\", or not enough arguments\n".as_ptr(), filename, self.cstr(2));
                        return;
                    }
                    let (a, b) = ((cfg.cvar)(self.cstr(1)) as f64, self.double(3));
                    match op {
                        b"==" => a == b,
                        b"!=" => a != b,
                        b">" => a > b,
                        b"<" => a < b,
                        b">=" => a >= b,
                        _ => a <= b,
                    }
                };
                if holds {
                    shader.dpshaderkill = k[2] == b's';
                }
            }
            // some q3 skies don't have the sky parm set
            b"sky" if n >= 2 => {
                shader.surfaceparms |= parm::SKY;
                copy_str(&mut shader.skyboxname, self.parm(1));
            }
            b"skyparms" if n >= 2 => {
                shader.surfaceparms |= parm::SKY;
                if atoi(self.cstr(1)) == 0 && self.parm(1) != b"-" {
                    copy_str(&mut shader.skyboxname, self.parm(1));
                }
            }
            b"cull" if n >= 2 => {
                if matches!(self.lower(1, &mut buf), b"disable" | b"none" | b"twosided") {
                    shader.textureflags |= TEXTUREFLAG_TWOSIDED;
                }
            }
            b"nomipmaps" => shader.surfaceparms |= parm::NOMIPMAPS,
            b"nopicmip" => shader.textureflags |= TEXTUREFLAG_NOPICMIP,
            b"polygonoffset" => shader.textureflags |= TEXTUREFLAG_POLYGONOFFSET,
            b"dppolygonoffset" => {
                shader.textureflags |= TEXTUREFLAG_POLYGONOFFSET;
                if n >= 2 {
                    shader.biaspolygonfactor = self.float(1);
                    shader.biaspolygonoffset = if n >= 3 { self.float(2) } else { 0.0 };
                }
            }
            b"dptransparentsort" if n >= 2 => {
                shader.textureflags |= TEXTUREFLAG_TRANSPARENTSORT;
                match self.lower(1, &mut buf) {
                    b"sky" => shader.transparentsort = TRANSPARENTSORT_SKY,
                    b"distance" => shader.transparentsort = TRANSPARENTSORT_DISTANCE,
                    b"hud" => shader.transparentsort = TRANSPARENTSORT_HUD,
                    _ => Con_DPrintf(c"%s parsing warning: unknown dptransparentsort category \"%s\", or not enough arguments\n".as_ptr(), filename, self.cstr(1)),
                }
            }
            b"dprefract" if n >= 5 => {
                shader.textureflags |= TEXTUREFLAG_REFRACTION;
                shader.refractfactor = self.float(1);
                shader.refractcolor4f = [self.float(2), self.float(3), self.float(4), 1.0];
            }
            b"dpreflect" if n >= 6 => {
                shader.textureflags |= TEXTUREFLAG_REFLECTION;
                shader.reflectfactor = self.float(1);
                shader.reflectcolor4f = [self.float(2), self.float(3), self.float(4), self.float(5)];
            }
            b"dpcamera" => shader.textureflags |= TEXTUREFLAG_CAMERA,
            b"dpwater" if n >= 12 => {
                shader.textureflags |= TEXTUREFLAG_WATERSHADER;
                shader.reflectmin = self.float(1);
                shader.reflectmax = self.float(2);
                shader.refractfactor = self.float(3);
                shader.reflectfactor = self.float(4);
                shader.refractcolor4f = [self.float(5), self.float(6), self.float(7), 1.0];
                shader.reflectcolor4f = [self.float(8), self.float(9), self.float(10), 1.0];
                shader.r_water_wateralpha = self.float(11);
            }
            b"dpwaterscroll" if n >= 3 => shader.r_water_waterscroll = [(1.0 / self.double(1)) as f32, (1.0 / self.double(2)) as f32],
            b"dpglossintensitymod" if n >= 2 => shader.specularscalemod = self.float(1),
            b"dpglossexponentmod" if n >= 2 => shader.specularpowermod = self.float(1),
            b"dprtlightambient" if n >= 2 => shader.rtlightambient = self.float(1),
            b"dpoffsetmapping" if n >= 2 => {
                match self.lower(1, &mut buf) {
                    b"disable" | b"none" | b"off" => shader.offsetmapping = OFFSETMAPPING_OFF,
                    b"default" | b"normal" => shader.offsetmapping = OFFSETMAPPING_DEFAULT,
                    b"linear" => shader.offsetmapping = OFFSETMAPPING_LINEAR,
                    b"relief" => shader.offsetmapping = OFFSETMAPPING_RELIEF,
                    _ => {}
                }
                if n >= 3 {
                    shader.offsetscale = self.float(2);
                }
                if n >= 5 {
                    match self.lower(3, &mut buf) {
                        b"bias" => shader.offsetbias = self.float(4),
                        b"match" => shader.offsetbias = (1.0 - self.double(4)) as f32,
                        b"match8" => shader.offsetbias = (1.0 - self.double(4) / 255.0) as f32,
                        b"match16" => shader.offsetbias = (1.0 - self.double(4) / 65535.0) as f32,
                        _ => {}
                    }
                }
            }
            b"deformvertexes" if n >= 2 => self.deform(shader),
            _ => {}
        }
    }

    unsafe fn deform(&self, shader: &mut Shader) {
        let Some(d) = shader.deforms.iter_mut().find(|d| d.deform == Q3DEFORM_NONE) else { return };
        // before the mode is known: an unknown one leaves its numbers for the next
        self.floats(2, &mut d.parms);
        let mut buf = [0; PATHLENGTH];
        d.deform = match self.lower(1, &mut buf) {
            b"projectionshadow" => Q3DEFORM_PROJECTIONSHADOW,
            b"autosprite" => Q3DEFORM_AUTOSPRITE,
            b"autosprite2" => Q3DEFORM_AUTOSPRITE2,
            b"text0" => Q3DEFORM_TEXT0,
            b"text1" => Q3DEFORM_TEXT1,
            b"text2" => Q3DEFORM_TEXT2,
            b"text3" => Q3DEFORM_TEXT3,
            b"text4" => Q3DEFORM_TEXT4,
            b"text5" => Q3DEFORM_TEXT5,
            b"text6" => Q3DEFORM_TEXT6,
            b"text7" => Q3DEFORM_TEXT7,
            b"bulge" => Q3DEFORM_BULGE,
            b"normal" => Q3DEFORM_NORMAL,
            b"wave" => {
                d.wavefunc = self.wavefunc(3);
                self.floats(4, &mut d.waveparms);
                Q3DEFORM_WAVE
            }
            b"move" => {
                d.wavefunc = self.wavefunc(5);
                self.floats(6, &mut d.waveparms);
                Q3DEFORM_MOVE
            }
            _ => return,
        };
    }

    /// A line of a layer.
    unsafe fn layer_line(&self, cfg: &Config, shader_lighting: &mut bool, layer: &mut Layer, filename: *const c_char) {
        let n = self.numparms;
        if n < 2 {
            return;
        }
        let (mut key, mut buf) = ([0; PATHLENGTH], [0; PATHLENGTH]);
        match self.lower(0, &mut key) {
            b"blendfunc" => {
                if n == 2 {
                    match self.lower(1, &mut buf) {
                        b"add" => layer.blendfunc = [GL_ONE, GL_ONE],
                        b"addalpha" => layer.blendfunc = [GL_SRC_ALPHA, GL_ONE],
                        b"filter" => layer.blendfunc = [GL_DST_COLOR, GL_ZERO],
                        b"blend" => layer.blendfunc = [GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA],
                        _ => {}
                    }
                } else if n == 3 {
                    for k in 0..2 {
                        layer.blendfunc[k] = match self.lower(k + 1, &mut buf) {
                            b"gl_zero" => GL_ZERO,
                            b"gl_src_color" => GL_SRC_COLOR,
                            b"gl_src_alpha" => GL_SRC_ALPHA,
                            b"gl_dst_color" => GL_DST_COLOR,
                            b"gl_dst_alpha" => GL_DST_ALPHA,
                            b"gl_one_minus_src_color" => GL_ONE_MINUS_SRC_COLOR,
                            b"gl_one_minus_src_alpha" => GL_ONE_MINUS_SRC_ALPHA,
                            b"gl_one_minus_dst_color" => GL_ONE_MINUS_DST_COLOR,
                            b"gl_one_minus_dst_alpha" => GL_ONE_MINUS_DST_ALPHA,
                            // also the default in case of a parsing error
                            _ => GL_ONE,
                        };
                    }
                }
            }
            b"alphafunc" => layer.alphatest = 1,
            k @ (b"map" | b"clampmap") => {
                if k[0] == b'c' {
                    layer.clampmap = 1;
                }
                layer.framerate = 1.0;
                self.textures(cfg, layer, 1, 1);
                if self.lower(1, &mut buf) == b"$lightmap" {
                    *shader_lighting = true;
                }
            }
            b"animmap" | b"animclampmap" if n >= 3 => {
                layer.framerate = self.float(1);
                self.textures(cfg, layer, 2, (n - 2).min(MAXFRAMES));
            }
            b"rgbgen" => {
                let g = &mut layer.rgbgen;
                self.floats(2, &mut g.parms);
                g.rgbgen = match self.lower(1, &mut buf) {
                    b"identity" => Q3RGBGEN_IDENTITY,
                    b"const" => Q3RGBGEN_CONST,
                    b"entity" => Q3RGBGEN_ENTITY,
                    b"exactvertex" => Q3RGBGEN_EXACTVERTEX,
                    b"identitylighting" => Q3RGBGEN_IDENTITYLIGHTING,
                    b"lightingdiffuse" => Q3RGBGEN_LIGHTINGDIFFUSE,
                    b"oneminusentity" => Q3RGBGEN_ONEMINUSENTITY,
                    b"oneminusvertex" => Q3RGBGEN_ONEMINUSVERTEX,
                    b"vertex" => Q3RGBGEN_VERTEX,
                    b"wave" => {
                        g.wavefunc = self.wavefunc(2);
                        self.floats(3, &mut g.waveparms);
                        Q3RGBGEN_WAVE
                    }
                    _ => {
                        Con_DPrintf(c"%s parsing warning: unknown rgbgen %s\n".as_ptr(), filename, self.cstr(1));
                        return;
                    }
                };
            }
            b"alphagen" => {
                let g = &mut layer.alphagen;
                self.floats(2, &mut g.parms);
                g.alphagen = match self.lower(1, &mut buf) {
                    b"identity" => Q3ALPHAGEN_IDENTITY,
                    b"const" => Q3ALPHAGEN_CONST,
                    b"entity" => Q3ALPHAGEN_ENTITY,
                    b"lightingspecular" => Q3ALPHAGEN_LIGHTINGSPECULAR,
                    b"oneminusentity" => Q3ALPHAGEN_ONEMINUSENTITY,
                    b"oneminusvertex" => Q3ALPHAGEN_ONEMINUSVERTEX,
                    b"portal" => Q3ALPHAGEN_PORTAL,
                    b"vertex" => Q3ALPHAGEN_VERTEX,
                    b"wave" => {
                        g.wavefunc = self.wavefunc(2);
                        self.floats(3, &mut g.waveparms);
                        Q3ALPHAGEN_WAVE
                    }
                    _ => {
                        Con_DPrintf(c"%s parsing warning: unknown alphagen %s\n".as_ptr(), filename, self.cstr(1));
                        return;
                    }
                };
            }
            b"texgen" | b"tcgen" => {
                let g = &mut layer.tcgen;
                self.floats(2, &mut g.parms);
                g.tcgen = match self.lower(1, &mut buf) {
                    b"base" | b"texture" => Q3TCGEN_TEXTURE,
                    b"environment" => Q3TCGEN_ENVIRONMENT,
                    b"lightmap" => Q3TCGEN_LIGHTMAP,
                    b"vector" => Q3TCGEN_VECTOR,
                    _ => {
                        Con_DPrintf(c"%s parsing warning: unknown tcgen mode %s\n".as_ptr(), filename, self.cstr(1));
                        return;
                    }
                };
            }
            b"tcmod" => match layer.tcmods.iter_mut().find(|m| m.tcmod == Q3TCMOD_NONE) {
                Some(m) => self.tcmod(m, filename),
                None => Con_DPrintf(c"%s parsing warning: too many tcmods on one layer\n".as_ptr(), filename),
            },
            _ => {}
        }
    }

    unsafe fn tcmod(&self, m: &mut q3shaderinfo_layer_tcmod_t, filename: *const c_char) {
        // as in deform(), an unknown mode leaves its numbers for the next
        self.floats(2, &mut m.parms);
        let mut buf = [0; PATHLENGTH];
        m.tcmod = match self.lower(1, &mut buf) {
            b"entitytranslate" => Q3TCMOD_ENTITYTRANSLATE,
            b"rotate" => Q3TCMOD_ROTATE,
            b"scale" => Q3TCMOD_SCALE,
            b"scroll" => Q3TCMOD_SCROLL,
            b"page" => Q3TCMOD_PAGE,
            b"stretch" => {
                m.wavefunc = self.wavefunc(2);
                self.floats(3, &mut m.waveparms);
                Q3TCMOD_STRETCH
            }
            b"transform" => Q3TCMOD_TRANSFORM,
            b"turb" => Q3TCMOD_TURBULENT,
            _ => {
                Con_DPrintf(c"%s parsing warning: unknown tcmod mode %s\n".as_ptr(), filename, self.cstr(1));
                return;
            }
        };
    }

    /// Gives a layer `count` texture names, the parameters from `first` on.
    unsafe fn textures(&self, cfg: &Config, layer: &mut Layer, first: usize, count: usize) {
        let table = &mut *cfg.table;
        layer.numframes = count as c_int;
        layer.texturename = table.alloc(count * size_of::<*mut c_char>()) as *mut *mut c_char;
        for i in 0..count {
            let name = self.parm(first + i);
            let s = table.alloc(name.len() + 1);
            s.copy_from_nonoverlapping(name.as_ptr(), name.len());
            *layer.texturename.add(i) = s as *mut c_char;
        }
    }

    /// A layer, from behind its opening brace to behind the closing one.
    unsafe fn layer(&mut self, cfg: &Config, r: &mut Reader, shader: *mut Shader, filename: *const c_char) {
        let index = (*shader).numlayers as usize;
        let layer: *mut Layer = if index < MAXLAYERS {
            (*shader).numlayers += 1;
            addr_of_mut!((*shader).layers[index])
        } else {
            // parse and process it anyway, just don't store it (so a map $lightmap or such stuff still is found)
            let dummy = addr_of_mut!(self.dummy);
            dummy.write_bytes(0, 1);
            dummy
        };
        (*layer).tcgen.tcgen = Q3TCGEN_TEXTURE;
        (*layer).blendfunc = [GL_ONE, GL_ZERO];
        while r.word() && !r.is(b'}') {
            // a line end only comes here as the string "\n"
            if r.is(b'\n') {
                continue;
            }
            self.line(r);
            if cfg.insane != 0 {
                Con_DPrintf(c"%s %i: ".as_ptr(), addr_of_mut!((*shader).name) as *const c_char, (*shader).numlayers - 1);
                self.print_line();
            }
            self.layer_line(cfg, &mut *addr_of_mut!((*shader).lighting), &mut *layer, filename);
            // the closing brace may end the last line
            if r.is(b'}') {
                break;
            }
        }

        if matches!((*layer).rgbgen.rgbgen, Q3RGBGEN_LIGHTINGDIFFUSE | Q3RGBGEN_VERTEX) {
            (*shader).lighting = true;
        }
        if (*layer).alphagen.alphagen == Q3ALPHAGEN_VERTEX {
            if index == 0 {
                // vertex controlled transparency
                (*shader).vertexalpha = true;
            } else {
                // multilayer terrain shader or similar
                (*shader).textureblendalpha = true;
                if cfg.force_terrain_alphaflag != 0 {
                    (*shader).layers[0].dptexflags |= TEXF_ALPHA;
                }
            }
        }
        let l = &mut *layer;
        // for a long while, DP treated GL_ONE GL_ONE as GL_SRC_ALPHA GL_ONE; this cvar brings back that behaviour
        if cfg.force_addalpha != 0 && l.blendfunc == [GL_ONE, GL_ONE] {
            l.blendfunc[0] = GL_SRC_ALPHA;
        }
        let alpha = |f: c_int| f == GL_SRC_ALPHA || f == GL_ONE_MINUS_SRC_ALPHA;
        l.dptexflags = 0;
        if l.alphatest != 0 || alpha(l.blendfunc[0]) || alpha(l.blendfunc[1]) {
            l.dptexflags |= TEXF_ALPHA;
        }
        if (*shader).surfaceparms & parm::NOMIPMAPS == 0 {
            l.dptexflags |= TEXF_MIPMAP;
        }
        if (*shader).textureflags & TEXTUREFLAG_NOPICMIP == 0 {
            l.dptexflags |= TEXF_PICMIP | TEXF_COMPRESS;
        }
        if l.clampmap != 0 {
            l.dptexflags |= TEXF_CLAMP;
        }
    }

    /// The shaders of one script.
    unsafe fn script(&mut self, cfg: &Config, r: &mut Reader, filename: *const c_char, first_file: bool) {
        while r.word() {
            let shader = (*cfg.table).blank();
            defaults(&mut *shader, cfg);
            strlcpy(&mut (*shader).name, r.token(), FUNC, line!());
            if !r.word() || !r.is(b'{') {
                Con_DPrintf(c"%s parsing error - expected \"{\", found \"%s\"\n".as_ptr(), filename, r.token_ptr());
                (*cfg.table).discard(0);
                break;
            }
            while r.word() && !r.is(b'}') {
                if r.is(b'{') {
                    self.layer(cfg, r, shader, filename);
                    continue;
                }
                self.line(r);
                // only in the first file does a brace behind other things on its line end the shader (and drop the line)
                if first_file && r.is(b'}') {
                    break;
                }
                if cfg.insane != 0 {
                    Con_DPrintf(c"%s: ".as_ptr(), addr_of_mut!((*shader).name) as *const c_char);
                    self.print_line();
                }
                if self.numparms >= 1 {
                    self.shader_line(cfg, &mut *shader, filename);
                }
            }
            let layers = (*shader).numlayers as usize;
            // hide this shader if a cvar said it should be killed
            if (*shader).dpshaderkill {
                (*shader).numlayers = 0;
            }
            // fix up multiple reflection types
            if (*shader).textureflags & TEXTUREFLAG_WATERSHADER != 0 {
                (*shader).textureflags &= !(TEXTUREFLAG_REFRACTION | TEXTUREFLAG_REFLECTION | TEXTUREFLAG_CAMERA);
            }
            (*cfg.table).add(layers);
        }
    }
}

/// The defaults that aren't zero. WHEN ADDING DEFAULTS HERE, REMEMBER TO PUT DEFAULTS IN ALL LOADERS: JUST GREP FOR
/// "specularscalemod = 1".
fn defaults(shader: &mut Shader, cfg: &Config) {
    shader.reflectmax = 1.0;
    shader.refractfactor = 1.0;
    shader.refractcolor4f = [1.0; 4];
    shader.reflectfactor = 1.0;
    shader.reflectcolor4f = [1.0; 4];
    shader.r_water_wateralpha = 1.0;
    shader.offsetmapping = if cfg.default_offsetmapping != 0.0 { OFFSETMAPPING_DEFAULT } else { OFFSETMAPPING_OFF };
    shader.offsetscale = cfg.default_offsetmapping_scale;
    shader.offsetbias = cfg.default_offsetmapping_bias;
    shader.biaspolygonoffset = cfg.default_polygonoffset;
    shader.biaspolygonfactor = cfg.default_polygonfactor;
    shader.transparentsort = TRANSPARENTSORT_DISTANCE;
    shader.specularscalemod = 1.0;
    shader.specularpowermod = 1.0;
}

/// How much memory a parser takes.
#[no_mangle]
pub extern "C" fn xrs_q3shaders_parsersize() -> usize {
    size_of::<Parser>()
}

/// Reads scripts/custinfoparms.txt.
///
/// # Safety
/// `parser` is zeroed memory of that size, aligned to 8; `cfg` is filled in (com_token has TOKEN_SIZE bytes); `text`
/// is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3shaders_custinfoparms(parser: *mut Parser, cfg: &Config, text: *const c_char) {
    (*parser).custinfoparms(&mut Reader::new(text, cfg.token, cfg.token_len));
}

/// Adds the shaders of the script `text` to the table. `fileindex` is its place among the scripts.
///
/// # Safety
/// As xrs_q3shaders_custinfoparms, with an initialized table; `filename` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3shaders_script(parser: *mut Parser, cfg: &Config, text: *const c_char, filename: *const c_char, fileindex: c_int) {
    (*parser).script(cfg, &mut Reader::new(text, cfg.token, cfg.token_len), filename, fileindex == 0);
}
