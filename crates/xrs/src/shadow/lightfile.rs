// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c (R_Shadow_LoadWorldLights, R_Shadow_SaveWorldLights, R_Shadow_LoadLightsFile,
// R_Shadow_LoadWorldLightsFromMap_LightArghliteTyrlite) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The files that hold a map's lights: .rtlights (read and written), .lights, and the light entities of a map.
//! sscanf and dpsnprintf stay in C, so numbers are read and rounded as ever.

use super::{bound, dot, records, Vec3};
use crate::msg::token::xrs_com_parsetoken_simple;
use crate::sys::{dlight_t, memexpandablearray_t};
use core::ffi::{c_char, c_int, c_uint, CStr};

extern "C" {
    fn atof(s: *const c_char) -> f64;
    fn atoi(s: *const c_char) -> c_int;
}

const LIGHTFLAG_REALTIMEMODE: c_int = 2;
const PFLAGS_NOSHADOW: c_int = 1;
const PFLAGS_CORONA: c_int = 2;

/// The arguments of R_Shadow_UpdateWorldLight; `xrs_worldlight_t` in engine/xrs_shadow.h.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WorldLight {
    pub origin: Vec3,
    pub radius: f32,
    pub color: Vec3,
    pub style: c_int,
    pub corona: f32,
    pub angles: Vec3,
    pub coronasizescale: f32,
    pub ambientscale: f32,
    pub diffusescale: f32,
    pub specularscale: f32,
    pub flags: c_int,
    pub shadow: c_int,
    /// MAX_QPATH, the size the format of sscanf has
    pub cubemapname: [c_char; 128],
}

/// a line of a .lights file; `xrs_lightsline_t`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LightsLine {
    pub origin: Vec3,
    pub falloff: f32,
    pub color: Vec3,
    pub subtract: f32,
    pub spotdir: Vec3,
    pub spotcone: f32,
    pub distbias: f32,
    pub style: c_int,
}

/// how reading a file ended; `xrs_lightsend_t`
#[repr(C)]
pub struct LightsEnd {
    /// the line reading stopped at, counted from 1, or 0; and how many values it had
    pub line: c_int,
    pub found: c_int,
    /// the file has more after the last complete line
    pub trailing: bool,
}

const _: () = {
    assert!(size_of::<WorldLight>() == 200 && core::mem::offset_of!(WorldLight, cubemapname) == 72);
    assert!(size_of::<LightsLine>() == 56 && size_of::<LightsEnd>() == 12);
};

const PLAIN: WorldLight = WorldLight { origin: [0.0; 3], radius: 0.0, color: [0.0; 3], style: 0, corona: 0.0, angles: [0.0; 3], coronasizescale: 0.25, ambientscale: 0.0, diffusescale: 1.0, specularscale: 1.0, flags: LIGHTFLAG_REALTIMEMODE, shadow: 1, cubemapname: [0; 128] };

type Add = unsafe extern "C" fn(*const WorldLight);

/// Calls `line` with each terminated line of `s`, until it returns a number of values that is not enough. A last line
/// without an end is not read.
unsafe fn lines(mut s: *mut c_char, mut line: impl FnMut(*const c_char) -> Option<c_int>) -> LightsEnd {
    let mut end = LightsEnd { line: 0, found: 0, trailing: false };
    let mut n = 0;
    while *s != 0 {
        let start = s;
        while !matches!(*s as u8, 0 | b'\n' | b'\r') {
            s = s.add(1);
        }
        if *s == 0 {
            break;
        }
        n += 1;
        let c = core::mem::replace(&mut *s, 0);
        let short = line(start);
        *s = c;
        if let Some(found) = short {
            end.line = n;
            end.found = found;
            break;
        }
        if *s as u8 == b'\r' {
            s = s.add(1);
        }
        if *s as u8 == b'\n' {
            s = s.add(1);
        }
    }
    end.trailing = *s != 0;
    end
}

/// the name without quotes around it
fn unquote(name: &mut [c_char; 128]) {
    const QUOTE: c_char = b'"' as c_char;
    let len = name.iter().position(|&c| c == 0).unwrap_or(127);
    if len >= 2 && name[0] == QUOTE && name[len - 1] == QUOTE {
        name.copy_within(1..len - 1, 0);
        name[len - 2] = 0;
    }
}

/// The lines of R_Shadow_LoadWorldLights. `scan` reads one with sscanf and returns how many values it has.
///
/// # Safety
/// `text` is a terminated string that can be written.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_readrtlights(text: *mut c_char, scan: unsafe extern "C" fn(*const c_char, *mut WorldLight) -> c_int, add: Add, end: *mut LightsEnd) {
    *end = lines(text, |mut t| {
        // values a line leaves out keep these; sscanf writes them in this order
        let mut l = PLAIN;
        if *t as u8 == b'!' {
            l.shadow = 0;
            t = t.add(1);
        }
        let found = scan(t, &mut l);
        if found < 8 {
            return Some(found);
        }
        if found < 13 {
            // not some of the angles
            l.angles = [0.0; 3];
        }
        unquote(&mut l.cubemapname);
        add(&l);
        None
    });
}

/// The lines of R_Shadow_LoadLightsFile (the format of hlight and tenebrae).
///
/// # Safety
/// As `xrs_shadow_readrtlights`.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_readlights(text: *mut c_char, scan: unsafe extern "C" fn(*const c_char, *mut LightsLine) -> c_int, add: Add, end: *mut LightsEnd) {
    *end = lines(text, |t| {
        let mut l = LightsLine::default();
        let found = scan(t, &mut l);
        if found < 14 {
            return Some(found);
        }
        let radius = ((dot(&l.color, &l.color) / (l.falloff * l.falloff * 8192.0 * 8192.0)) as f64).sqrt() as f32;
        add(&WorldLight { origin: l.origin, radius: bound(15.0, radius, 4096.0), color: l.color.map(|c| c * (2.0 / 8388608.0)), style: l.style, ..PLAIN });
        None
    });
}

/// How R_Shadow_SaveWorldLights writes a light: with everything, without the scales and flags, or without the cubemap,
/// corona and angles too.
fn detail(l: &dlight_t) -> c_int {
    if l.coronasizescale != 0.25 || l.ambientscale != 0.0 || l.diffusescale != 1.0 || l.specularscale != 1.0 || l.flags != LIGHTFLAG_REALTIMEMODE {
        2
    } else if l.cubemapname[0] != 0 || l.corona != 0.0 || l.angles.iter().any(|&a| a != 0.0) {
        1
    } else {
        0
    }
}

/// Writes the .rtlights file of `world` to `buf`, `*size` bytes. `print` adds a line for a light (dpsnprintf, at most
/// `room` bytes with the terminator) and returns its length; `grow` makes the buffer larger, keeping `used` bytes.
/// Returns the length of the text.
///
/// # Safety
/// `world` is r_shadow_worldlightsarray.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_writertlights(world: &memexpandablearray_t, buf: *mut *mut c_char, room: usize, print: unsafe extern "C" fn(*mut c_char, usize, *const dlight_t, c_int) -> usize, grow: unsafe extern "C" fn(*mut c_char, usize, usize) -> *mut c_char) -> usize {
    let (mut used, mut size) = (0, 0);
    for (_, l) in records::<dlight_t>(world) {
        if used + room > size {
            size = (used + room) * 2;
            *buf = grow(*buf, used, size);
        }
        used += print((*buf).add(used), room, l, detail(&*l));
    }
    used
}

/// What reading the entities of a map needs; `xrs_mapentities_t`.
#[repr(C)]
pub struct MapEntities {
    pub data: *const c_char,
    pub com_token: *mut c_char,
    pub com_token_len: *mut c_uint,
    /// dp_strlcpy of a key, 256 bytes
    pub copykey: unsafe extern "C" fn(*mut c_char, *const c_char),
    /// sscanf for up to 4 floats
    pub scan: unsafe extern "C" fn(*const c_char, *mut [f32; 4]) -> c_int,
    pub add: Add,
    /// r_editlights_quakelightsizescale
    pub sizescale: f32,
    /// a map of quake 3
    pub q3: bool,
}

const _: () = assert!(size_of::<MapEntities>() == 56);

/// a light entity
struct Entity {
    islight: bool,
    origin: Vec3,
    angles: Vec3,
    color: Vec3,
    light: [f32; 4],
    /// for lights without a color of their own
    overridecolor: Vec3,
    fadescale: f32,
    lightscale: f32,
    style: c_int,
    skin: c_int,
    pflags: c_int,
    /// tyrlite/hmap2 light types in the delay field
    kind: c_int,
}

/// (int) of a double, as x86 does it
fn int(d: f64) -> c_int {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    if !(d > -2147483649.0 && d < 2147483648.0) {
        return c_int::MIN;
    }
    d as c_int
}

impl Entity {
    const NEW: Entity = Entity { islight: false, origin: [0.0; 3], angles: [0.0; 3], color: [1.0; 3], light: [1.0, 1.0, 1.0, 300.0], overridecolor: [1.0; 3], fadescale: 1.0, lightscale: 1.0, style: 0, skin: 0, pflags: 0, kind: 0 };

    unsafe fn set(&mut self, m: &MapEntities, key: &[u8], value: *const c_char) {
        let vector = |to: &mut Vec3| {
            let mut v = [to[0], to[1], to[2], 0.0];
            // (a 4th number is read too, but not used)
            (m.scan)(value, &mut v);
            to.copy_from_slice(&v[..3]);
        };
        match key {
            b"light" => {
                let mut v = [0.0; 4];
                match (m.scan)(value, &mut v) {
                    // quake
                    1 => self.light = [v[0] * (1.0 / 256.0), v[0] * (1.0 / 256.0), v[0] * (1.0 / 256.0), v[0]],
                    // halflife
                    4 => self.light = [v[0] * (1.0 / 255.0), v[1] * (1.0 / 255.0), v[2] * (1.0 / 255.0), v[3]],
                    _ => {}
                }
            }
            b"delay" => self.kind = atoi(value),
            b"origin" => vector(&mut self.origin),
            b"angle" => self.angles = [0.0, atof(value) as f32, 0.0],
            b"angles" => vector(&mut self.angles),
            b"color" => vector(&mut self.color),
            b"wait" => self.fadescale = atof(value) as f32,
            b"classname" => {
                let class = CStr::from_ptr(value).to_bytes();
                if class.starts_with(b"light") {
                    self.islight = true;
                    match class {
                        b"light_fluoro" | b"light_fluorospark" => self.overridecolor = [1.0; 3],
                        b"light_globe" => self.overridecolor = [1.0, 0.8, 0.4],
                        b"light_flame_large_yellow" | b"light_flame_small_yellow" | b"light_torch_small_white" | b"light_torch_small_walltorch" => self.overridecolor = [1.0, 0.5, 0.1],
                        _ => {}
                    }
                }
            }
            b"style" => self.style = atoi(value),
            b"skin" => self.skin = int(atof(value)),
            b"pflags" => self.pflags = int(atof(value)),
            b"scale" if m.q3 => self.lightscale = atof(value) as f32,
            b"fade" if m.q3 => self.fadescale = atof(value) as f32,
            _ => {}
        }
    }

    /// the light this makes, if it is one that reaches anything
    fn light(&self, sizescale: f32) -> Option<WorldLight> {
        let or1 = |s: f32| if s <= 0.0 { 1.0 } else { s };
        let mut color = self.color;
        if color[0] == color[1] && color[0] == color[2] {
            for (c, o) in color.iter_mut().zip(self.overridecolor) {
                *c *= o;
            }
        }
        let mut radius = self.light[3] * sizescale * or1(self.lightscale) / or1(self.fadescale);
        for (c, l) in color.iter_mut().zip(self.light) {
            *c *= l;
        }
        // LIGHTTYPE_RECIPX and LIGHTTYPE_RECIPXX
        if self.kind == 1 || self.kind == 2 {
            radius *= 2.0;
            color = color.map(|c| c * (1.0 / 16.0));
        }
        if !(radius >= 1.0) {
            return None;
        }
        let mut l = WorldLight {
            // the C adds an offset that is always 0, which makes -0 into 0
            origin: self.origin.map(|o| o + 0.0),
            radius,
            color,
            style: self.style,
            corona: if self.pflags & PFLAGS_CORONA != 0 { 1.0 } else { 0.0 },
            angles: self.angles,
            shadow: (self.pflags & PFLAGS_NOSHADOW == 0) as c_int,
            ..PLAIN
        };
        if self.skin >= 16 {
            let name = format!("cubemaps/{}", self.skin);
            for (d, s) in l.cubemapname.iter_mut().zip(name.bytes()) {
                *d = s as c_char;
            }
        }
        Some(l)
    }
}

/// The entities of R_Shadow_LoadWorldLightsFromMap_LightArghliteTyrlite.
///
/// # Safety
/// `m` is filled; its text is terminated and not in com_token.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_readmaplights(m: &MapEntities) {
    let mut data = m.data;
    let mut token = || xrs_com_parsetoken_simple(&mut data, false, false, true, m.com_token, m.com_token_len);
    while token() && *m.com_token as u8 == b'{' {
        let mut e = Entity::NEW;
        // until the end of the entity, or of the text
        while token() && *m.com_token as u8 != b'}' {
            let mut key = [0; 256];
            (m.copykey)(key.as_mut_ptr(), m.com_token.add((*m.com_token as u8 == b'_') as usize));
            let mut key = CStr::from_ptr(key.as_ptr()).to_bytes();
            // remove trailing spaces
            while let [rest @ .., b' '] = key {
                key = rest;
            }
            if !token() {
                break;
            }
            e.set(m, key, m.com_token);
        }
        if e.islight {
            if let Some(l) = e.light(m.sizescale) {
                (m.add)(&l);
            }
        }
    }
}
