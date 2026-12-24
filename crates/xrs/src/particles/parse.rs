// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_particles.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! CL_Particles_ParseEffectInfo: effectinfo.txt, one property a line. As in the C, a line with a wrong number of
//! values ends the reading of the file, and so does the end of the text: a last line without a line end is ignored.

use super::effects::{effects, text, Effects, BASELINE, DEFINED, FORCENEAREST, INFOS, NAME, NAMES, NOTUNDERWATER, UNDERWATER};
use super::env::Env;
use super::spawn::{ADD, ALPHA, BILLBOARD, HBEAM, INVMOD, ORIENTED, SPARK};
use super::*;
use crate::msg::token::{parse, Syntax, Token, TOKEN_SIZE};
use core::ffi::{c_char, c_double, c_long};

extern "C" {
    fn atof(s: *const c_char) -> c_double;
    fn strtol(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_long;
}

const ARGS: usize = 16;
const ARG: usize = 1024;

/// a line in words, each cut to 1023 characters and terminated; words after the 16th are dropped
struct Line {
    argc: usize,
    len: [usize; ARGS],
    argv: [[u8; ARG]; ARGS],
    token: [u8; TOKEN_SIZE],
}
static mut LINE: Line = Line { argc: 0, len: [0; ARGS], argv: [[0; ARG]; ARGS], token: [0; TOKEN_SIZE] };

impl Line {
    /// the text behind the line, or null at the end of the text
    unsafe fn read(&mut self, e: &Env, mut p: *const u8) -> *const u8 {
        const SYNTAX: Syntax = Syntax { newlines: true, backslash: false, comments: true, quakec: false };
        self.argc = 0;
        loop {
            let mut t = Token { text: self.token.as_mut_ptr(), len: 0 };
            p = parse(p, SYNTAX, &mut t);
            let len = t.len;
            if p.is_null() || self.token[..len] == *b"\n" {
                return p;
            }
            if self.argc < ARGS {
                let arg = &mut self.argv[self.argc];
                let n = len.min(ARG - 1);
                arg[..n].copy_from_slice(&self.token[..n]);
                arg[n] = 0;
                if len > n {
                    truncated(e, arg.as_ptr() as *const c_char, n);
                }
                self.len[self.argc] = n;
                self.argc += 1;
            }
        }
    }

    fn word(&self, i: usize) -> &[u8] {
        &self.argv[i][..if i < self.argc { self.len[i] } else { 0 }]
    }
    fn ptr(&self, i: usize) -> *const c_char {
        self.argv[i].as_ptr() as *const c_char
    }
    unsafe fn float(&self, i: usize) -> f32 {
        atof(self.ptr(i)) as f32
    }
    /// decimal, 0x hexadecimal or 0 octal
    unsafe fn int(&self, i: usize) -> c_long {
        strtol(self.ptr(i), core::ptr::null_mut(), 0)
    }
}

/// the warning of dp_strlcpy
unsafe fn truncated(e: &Env, dst: *const c_char, max: usize) {
    (e.printf)(c"^3%s:%u: src string unterminated or truncated to %lu bytes: \"%s\"\n".as_ptr(), c"CL_Particles_ParseEffectInfo".as_ptr(), line!(), max as core::ffi::c_ulong, dst);
}

/// where messages say they come from
struct Place {
    file: *const c_char,
    line: c_int,
}

/// the end of reading this file
struct Stop;

/// The entry for an "effect" line: the one of that name still without properties, or a new one.
unsafe fn effect(e: &Env, fx: &mut Effects, at: &Place, l: &Line) -> Result<usize, Stop> {
    let full = || {
        (e.printf)(c"%s:%i: too many effects!\n".as_ptr(), at.file, at.line);
        Stop
    };
    if fx.num >= INFOS {
        return Err(full());
    }
    let name = l.word(1);
    let index = match fx.find(e.names, name) {
        Some(i) => i,
        None if fx.names == NAMES => return Err(full()),
        None => {
            let i = fx.names;
            let n = name.len().min(NAME - 1);
            let dst = &mut *e.names.add(i);
            dst.fill(0);
            core::ptr::copy_nonoverlapping(name.as_ptr() as *const c_char, dst.as_mut_ptr(), n);
            if name.len() > n {
                truncated(e, dst.as_ptr(), n);
            }
            // an empty name leaves the number free for the next new one, as in the C
            if n > 0 {
                fx.remember(e.names, text(dst.as_ptr()));
            }
            i
        }
    };
    if fx.undefined[index] != 0 {
        return Ok(fx.undefined[index] as usize - 1);
    }
    let i = fx.num;
    fx.num += 1;
    fx.infos[i] = Info { effect: index as c_int, ..BASELINE };
    fx.undefined[index] = i as u16 + 1;
    Ok(i)
}

/// the type with its blend mode and orientation (particletype[])
fn particle_type(name: &[u8]) -> Option<(u8, c_int, c_int)> {
    Some(match name {
        b"alphastatic" => (PT_ALPHASTATIC, ALPHA, BILLBOARD),
        b"static" => (PT_STATIC, ADD, BILLBOARD),
        b"spark" => (PT_SPARK, ADD, SPARK),
        b"beam" => (PT_BEAM, ADD, HBEAM),
        b"rain" => (PT_RAIN, ADD, SPARK),
        b"raindecal" => (PT_RAINDECAL, ADD, ORIENTED),
        b"snow" => (PT_SNOW, ADD, BILLBOARD),
        b"bubble" => (PT_BUBBLE, ADD, BILLBOARD),
        b"blood" => (PT_BLOOD, INVMOD, BILLBOARD),
        b"smoke" => (PT_SMOKE, ADD, BILLBOARD),
        b"decal" => (PT_DECAL, INVMOD, ORIENTED),
        b"entityparticle" => (PT_ENTITYPARTICLE, ALPHA, BILLBOARD),
        _ => return None,
    })
}
/// blend mode and orientation of a type number, for a line whose type is unknown
fn type_defaults(kind: c_int) -> (c_int, c_int) {
    match kind as u8 {
        PT_ALPHASTATIC | PT_ENTITYPARTICLE => (ALPHA, BILLBOARD),
        PT_SPARK | PT_RAIN => (ADD, SPARK),
        PT_BEAM => (ADD, HBEAM),
        PT_RAINDECAL => (ADD, ORIENTED),
        PT_BLOOD => (INVMOD, BILLBOARD),
        PT_DECAL => (INVMOD, ORIENTED),
        _ => (ADD, BILLBOARD),
    }
}

use super::effects::Info;

/// sets the property of a line
unsafe fn property(e: &Env, info: &mut Info, at: &Place, l: &Line) -> Result<(), Stop> {
    // the number of values must be right
    let need = |n: usize| {
        if l.argc == n + 1 {
            return Ok(());
        }
        (e.printf)(c"%s:%i: error while parsing: %s given %i parameters, should be %i parameters\n".as_ptr(), at.file, at.line, l.ptr(0), l.argc as c_int, n as c_int + 1);
        Err(Stop)
    };
    let unknown = |format: &core::ffi::CStr, i: usize| (e.printf)(format.as_ptr(), at.file, at.line, l.ptr(i));
    let floats = |to: &mut [f32]| -> Result<(), Stop> {
        need(to.len())?;
        for (k, v) in to.iter_mut().enumerate() {
            *v = l.float(k + 1);
        }
        Ok(())
    };
    let ints = |to: &mut [c_int; 2]| -> Result<(), Stop> {
        need(2)?;
        *to = [l.int(1) as c_int, l.int(2) as c_int];
        Ok(())
    };
    let one = core::slice::from_mut::<f32>;
    match l.word(0) {
        b"countabsolute" => floats(one(&mut info.countabsolute))?,
        b"count" => floats(one(&mut info.countmultiplier))?,
        b"type" => {
            need(1)?;
            match particle_type(l.word(1)) {
                Some((kind, blend, orientation)) => {
                    (info.kind, info.blend, info.orientation) = (kind as c_int, blend, orientation);
                    if kind == PT_BLOOD {
                        info.gravity = 1.0;
                    }
                }
                None => {
                    unknown(c"%s:%i: unrecognized particle type %s\n", 1);
                    (info.blend, info.orientation) = type_defaults(info.kind);
                }
            }
        }
        b"blend" => {
            need(1)?;
            match l.word(1) {
                b"alpha" => info.blend = ALPHA,
                b"add" => info.blend = ADD,
                b"invmod" => info.blend = INVMOD,
                _ => unknown(c"%s:%i: unrecognized blendmode %s\n", 1),
            }
        }
        b"orientation" => {
            need(1)?;
            match l.word(1) {
                b"billboard" => info.orientation = BILLBOARD,
                b"spark" => info.orientation = SPARK,
                b"oriented" => info.orientation = ORIENTED,
                b"beam" => info.orientation = HBEAM,
                _ => unknown(c"%s:%i: unrecognized orientation %s\n", 1),
            }
        }
        b"color" => ints(&mut info.color)?,
        b"tex" => ints(&mut info.tex)?,
        b"size" => floats(&mut info.size[..2])?,
        b"sizeincrease" => floats(&mut info.size[2..])?,
        b"alpha" => floats(&mut info.alpha)?,
        b"time" => floats(&mut info.time)?,
        b"gravity" => floats(one(&mut info.gravity))?,
        b"bounce" => floats(one(&mut info.bounce))?,
        b"airfriction" => floats(one(&mut info.airfriction))?,
        b"liquidfriction" => floats(one(&mut info.liquidfriction))?,
        b"originoffset" => floats(&mut info.originoffset)?,
        b"relativeoriginoffset" => floats(&mut info.relativeoriginoffset)?,
        b"velocityoffset" => floats(&mut info.velocityoffset)?,
        b"relativevelocityoffset" => floats(&mut info.relativevelocityoffset)?,
        b"originjitter" => floats(&mut info.originjitter)?,
        b"velocityjitter" => floats(&mut info.velocityjitter)?,
        b"velocitymultiplier" => floats(one(&mut info.velocitymultiplier))?,
        b"lightradius" => floats(one(&mut info.lightradiusstart))?,
        b"lightradiusfade" => floats(one(&mut info.lightradiusfade))?,
        b"lighttime" => floats(one(&mut info.lighttime))?,
        b"lightcolor" => floats(&mut info.lightcolor)?,
        b"lightshadow" => {
            need(1)?;
            info.lightshadow = l.int(1) != 0;
        }
        b"lightcubemapnum" => {
            need(1)?;
            info.lightcubemapnum = l.int(1) as c_int;
        }
        b"lightcorona" => {
            // whole numbers
            need(2)?;
            info.lightcorona = [l.int(1) as f32, l.int(2) as f32];
        }
        b"underwater" => {
            need(0)?;
            info.flags |= UNDERWATER;
        }
        b"notunderwater" => {
            need(0)?;
            info.flags |= NOTUNDERWATER;
        }
        b"trailspacing" => {
            floats(one(&mut info.trailspacing))?;
            if info.trailspacing > 0.0 {
                info.countmultiplier = 1.0 / info.trailspacing;
            }
        }
        b"stretchfactor" => floats(one(&mut info.stretchfactor))?,
        b"staincolor" => ints(&mut info.staincolor)?,
        b"stainalpha" => floats(&mut info.stainalpha)?,
        b"stainsize" => floats(&mut info.stainsize)?,
        b"staintex" => ints(&mut info.staintex)?,
        b"stainless" => {
            info.staintex[0] = -2;
            info.staincolor = [-1, -1];
            info.stainalpha = [1.0, 1.0];
            info.stainsize = [2.0, 2.0];
        }
        b"rotate" => floats(&mut info.rotate)?,
        b"forcenearest" => {
            need(0)?;
            info.flags |= FORCENEAREST;
        }
        _ => unknown(c"%s:%i: skipping unknown command %s\n", 0),
    }
    Ok(())
}

unsafe fn parse_file(e: &Env, fx: &mut Effects, mut p: *const u8, file: *const c_char) -> Result<(), Stop> {
    let l = &mut *core::ptr::addr_of_mut!(LINE);
    let mut current = None;
    let mut at = Place { file, line: 0 };
    loop {
        at.line += 1;
        p = l.read(e, p);
        if p.is_null() {
            return Ok(());
        }
        if l.argc == 0 {
            continue;
        }
        if l.word(0) == b"effect" {
            if l.argc != 2 {
                (e.printf)(c"%s:%i: error while parsing: %s given %i parameters, should be %i parameters\n".as_ptr(), at.file, at.line, l.ptr(0), l.argc as c_int, 2 as c_int);
                return Err(Stop);
            }
            current = Some(effect(e, fx, &at, l)?);
            continue;
        }
        let Some(i) = current else {
            (e.printf)(c"%s:%i: command %s encountered before effect\n".as_ptr(), at.file, at.line, l.ptr(0));
            return Err(Stop);
        };
        let info = &mut fx.infos[i];
        if info.flags & DEFINED == 0 {
            info.flags |= DEFINED;
            fx.undefined[info.effect as usize] = 0;
        }
        property(e, info, &at, l)?;
    }
}

/// Forgets all effects. particleeffectname holds the first `standard` names and zeros.
///
/// # Safety
/// `e` as in cl_particles.c
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_effects_reset(e: &Env, standard: c_int) {
    (*effects()).reset(e.names, standard as usize);
}

/// Adds the effects of a file (CL_Particles_ParseEffectInfo).
///
/// # Safety
/// `e` as in cl_particles.c, `data` and `filename` NUL-terminated
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_effects_parse(e: &Env, data: *const c_char, filename: *const c_char) {
    let fx = &mut *effects();
    let _ = parse_file(e, fx, data as *const u8, filename);
    fx.finish();
}
