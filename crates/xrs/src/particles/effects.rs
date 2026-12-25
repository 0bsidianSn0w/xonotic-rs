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

//! The table of effectinfo.txt: each entry spawns one kind of particle, and an effect is all entries of its name.
//!
//! The C looks at every entry for each effect (Xonotic has 831 of 344 bytes); here `RANGES` and `ORDER` lead straight
//! to those of one effect. Names are found by hash instead of comparing with each.

use super::spawn::{ALPHA, BILLBOARD};
use super::*;
use core::ffi::{c_char, CStr};
use core::ptr::addr_of_mut;

/// MAX_PARTICLEEFFECTNAME, MAX_PARTICLEEFFECTINFO
pub const NAMES: usize = 4096;
pub const INFOS: usize = 8192;
/// their size
pub const NAME: usize = 64;

pub const UNDERWATER: u32 = 1;
pub const NOTUNDERWATER: u32 = 2;
pub const FORCENEAREST: u32 = 4;
/// has at least one property
pub const DEFINED: u32 = 1 << 31;
/// (not in the C) relative offsets need the directions of the effect, see `Info::needs_basis`
pub const BASIS: u32 = 1 << 30;

/// particleeffectinfo_t: what decides whether and how many come first, the light, which few have, last.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Info {
    pub flags: u32,
    pub effect: c_int,
    /// what is left of a particle when an effect spawns a fraction, for the next time
    pub accumulator: f64,
    /// number of particles: countabsolute + count asked for * countmultiplier * quality
    pub countabsolute: f32,
    pub countmultiplier: f32,
    /// > 0: evenly spaced on a line, not in a box
    pub trailspacing: f32,
    pub lightradiusstart: f32,
    pub kind: c_int,
    pub blend: c_int,
    pub orientation: c_int,
    /// random from [0] to [1] - 1; [0] if that isn't more
    pub tex: [c_int; 2],
    pub staintex: [c_int; 2],
    // the rest is read when something spawns
    pub color: [c_int; 2],
    pub staincolor: [c_int; 2],
    /// from, to, increase per second
    pub size: [f32; 3],
    /// from, to, decrease per second
    pub alpha: [f32; 3],
    pub time: [f32; 2],
    pub gravity: f32,
    pub bounce: f32,
    pub airfriction: f32,
    pub liquidfriction: f32,
    pub stretchfactor: f32,
    pub velocitymultiplier: f32,
    pub originoffset: [f32; 3],
    pub originjitter: [f32; 3],
    pub velocityoffset: [f32; 3],
    pub velocityjitter: [f32; 3],
    pub stainalpha: [f32; 2],
    pub stainsize: [f32; 2],
    /// angle from, to, spin from, to
    pub rotate: [f32; 4],
    pub relativeoriginoffset: [f32; 3],
    pub relativevelocityoffset: [f32; 3],
    pub lightradiusfade: f32,
    pub lighttime: f32,
    pub lightcolor: [f32; 3],
    pub lightcorona: [f32; 2],
    pub lightcubemapnum: c_int,
    pub lightshadow: bool,
}

/// baselineparticleeffectinfo: an entry without properties
pub const BASELINE: Info = Info {
    flags: 0,
    effect: 0,
    accumulator: 0.0,
    countabsolute: 0.0,
    countmultiplier: 0.0,
    trailspacing: 0.0,
    lightradiusstart: 0.0,
    kind: PT_ALPHASTATIC as c_int,
    blend: ALPHA,
    orientation: BILLBOARD,
    tex: [63, 63],
    staintex: [-1, -1],
    color: [0xFFFFFF, 0xFFFFFF],
    staincolor: [-1, -1],
    size: [1.0, 1.0, 0.0],
    alpha: [0.0, 256.0, 256.0],
    time: [16777216.0, 16777216.0],
    gravity: 0.0,
    bounce: 0.0,
    airfriction: 0.0,
    liquidfriction: 0.0,
    stretchfactor: 1.0,
    velocitymultiplier: 0.0,
    originoffset: [0.0; 3],
    originjitter: [0.0; 3],
    velocityoffset: [0.0; 3],
    velocityjitter: [0.0; 3],
    stainalpha: [1.0, 1.0],
    stainsize: [2.0, 2.0],
    rotate: [0.0, 360.0, 0.0, 0.0],
    relativeoriginoffset: [0.0; 3],
    relativevelocityoffset: [0.0; 3],
    lightradiusfade: 0.0,
    lighttime: 16777216.0,
    lightcolor: [1.0; 3],
    lightcorona: [1.0, 0.25],
    lightcubemapnum: 0,
    lightshadow: true,
};

impl Info {
    /// Whether the relative offsets matter. If all are 0, what they add to the position and velocity is +0 or -0;
    /// originoffset and velocityoffset are added later, and unless one of those is -0 the sum is the same for both.
    fn needs_basis(&self) -> bool {
        let minus_zero = |v: &f32| v.to_bits() == (-0.0f32).to_bits();
        self.relativeoriginoffset.iter().chain(&self.relativevelocityoffset).any(|v| *v != 0.0) || self.originoffset.iter().chain(&self.velocityoffset).any(minus_zero)
    }
}

const HASHES: usize = NAMES * 2;

pub struct Effects {
    pub infos: [Info; INFOS],
    pub num: usize,
    /// for each effect, where its entries start in `order` and how many there are; only those with properties
    ranges: [(u16, u16); NAMES],
    order: [u16; INFOS],
    /// names used, counting the empty one of effect 0; the names are in the engine's particleeffectname
    pub names: usize,
    /// open addressing: numbers of names, 0 is free
    hashes: [u16; HASHES],
    /// 1 + the entry of an effect that has no property yet; there is never more than one
    pub undefined: [u16; NAMES],
}

/// as big as the C's table, and like that only touched as far as it is used
static mut EFFECTS: Effects = Effects { infos: [Info { effect: 0, ..ZERO }; INFOS], num: 0, ranges: [(0, 0); NAMES], order: [0; INFOS], names: 0, hashes: [0; HASHES], undefined: [0; NAMES] };
// SAFETY: plain numbers; all zero keeps the table out of the program file
const ZERO: Info = unsafe { core::mem::zeroed() };

/// The table. Only the engine's main thread uses it, and nothing keeps a reference over a call that may load effects.
#[inline(always)]
pub unsafe fn effects() -> *mut Effects {
    addr_of_mut!(EFFECTS)
}

fn hash(name: &[u8]) -> usize {
    let h = name.iter().fold(2166136261u32, |h, &c| (h ^ c as u32).wrapping_mul(16777619));
    (h ^ h >> 15) as usize % HASHES
}

pub unsafe fn text<'a>(s: *const c_char) -> &'a [u8] {
    CStr::from_ptr(s).to_bytes()
}

impl Effects {
    /// forgets everything; `names` holds the standard names (all different and not empty after the first)
    pub unsafe fn reset(&mut self, names: *const [c_char; NAME], standard: usize) {
        self.num = 0;
        self.ranges.fill((0, 0));
        self.hashes.fill(0);
        self.undefined.fill(0);
        self.names = 1;
        for i in 1..standard {
            self.remember(names, text(names.add(i) as *const c_char));
        }
    }

    /// The number of a name. The engine keeps 63 characters of a name, so a longer one is never found.
    pub unsafe fn find(&self, names: *const [c_char; NAME], name: &[u8]) -> Option<usize> {
        let mut h = hash(name);
        while self.hashes[h] != 0 {
            let i = self.hashes[h] as usize;
            if text(names.add(i) as *const c_char) == name {
                return Some(i);
            }
            h = (h + 1) % HASHES;
        }
        None
    }

    /// gives the next number to the name already stored there
    pub unsafe fn remember(&mut self, names: *const [c_char; NAME], name: &[u8]) {
        // of two names cut to the same text the first is the one found
        if self.find(names, name).is_none() {
            let mut h = hash(name);
            while self.hashes[h] != 0 {
                h = (h + 1) % HASHES;
            }
            self.hashes[h] = self.names as u16;
        }
        self.names += 1;
    }

    /// after loading: sorts the entries by effect, keeping their order
    pub fn finish(&mut self) {
        let infos = &mut self.infos[..self.num];
        self.ranges.fill((0, 0));
        for i in infos.iter_mut().filter(|i| i.flags & DEFINED != 0) {
            i.flags = i.flags & !BASIS | if i.needs_basis() { BASIS } else { 0 };
            self.ranges[i.effect as usize].1 += 1;
        }
        let mut start = 0;
        for r in &mut self.ranges {
            r.0 = start;
            start += r.1;
            r.1 = 0;
        }
        for (k, i) in infos.iter().enumerate().filter(|(_, i)| i.flags & DEFINED != 0) {
            let r = &mut self.ranges[i.effect as usize];
            self.order[(r.0 + r.1) as usize] = k as u16;
            r.1 += 1;
        }
    }

    /// the entries of an effect, as indices into `infos`
    #[inline]
    pub fn of(&self, effect: usize) -> &[u16] {
        let (start, n) = self.ranges[effect];
        &self.order[start as usize..start as usize + n as usize]
    }
}

/// CL_ParticleEffectIndexForName: 0 if there is none
///
/// # Safety
/// `names` is particleeffectname, `name` NUL-terminated
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_effectindex(names: *const [c_char; NAME], name: *const c_char) -> c_int {
    (*effects()).find(names, text(name)).unwrap_or(0) as c_int
}
