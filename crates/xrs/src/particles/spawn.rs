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

//! CL_NewParticle: takes the first free slot and fills it.

use super::env::{on, Env};
use super::random::{between, in_sphere, lhrandom, one_of_8, rand};
use super::v4::c_int as cvt;
use super::*;
use crate::q3load::geometry::linear_from_srgb;
use core::mem::MaybeUninit;
use core::ptr::null_mut;

pub const TEX_SMOKE: c_int = 0;
pub const TEX_BULLETDECAL: c_int = 8;
pub const TEX_BLOODDECAL: c_int = 16;
pub const TEX_BLOODPARTICLE: c_int = 24;
pub const TEX_RAINSPLASH: c_int = 32;
pub const TEX_SQUARE: c_int = 33;
pub const TEX_BEAM: c_int = 60;
pub const TEX_RAINDROP: c_int = 61;
pub const TEX_BUBBLE: c_int = 62;
pub const TEX_PARTICLE: c_int = 63;

pub const ALPHA: c_int = PBLEND_ALPHA as c_int;
pub const ADD: c_int = PBLEND_ADD as c_int;
pub const INVMOD: c_int = PBLEND_INVMOD as c_int;
pub const BILLBOARD: c_int = PARTICLE_BILLBOARD as c_int;
pub const SPARK: c_int = PARTICLE_SPARK as c_int;
pub const ORIENTED: c_int = PARTICLE_ORIENTED_DOUBLESIDED as c_int;
pub const VBEAM: c_int = PARTICLE_VBEAM as c_int;
pub const HBEAM: c_int = PARTICLE_HBEAM as c_int;

const SUPERCONTENTS_SOLID: c_int = 1;
const SUPERCONTENTS_LIQUIDS: c_int = 14;

/// The arguments of CL_NewParticle, xrs_newparticle_t. PLAIN has what most of the built-in effects use.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct New {
    pub sortorigin: [f32; 3],
    pub org: [f32; 3],
    pub vel: [f32; 3],
    /// the color is a random mix of the two (0xRRGGBB)
    pub color: [c_int; 2],
    pub tex: c_int,
    pub size: f32,
    pub sizeincrease: f32,
    pub alpha: f32,
    pub alphafade: f32,
    pub gravity: f32,
    pub bounce: f32,
    pub airfriction: f32,
    pub liquidfriction: f32,
    pub originjitter: f32,
    pub velocityjitter: f32,
    /// 0: until it has faded
    pub lifetime: f32,
    pub stretch: f32,
    pub staincolor: [c_int; 2],
    pub staintex: c_int,
    pub stainalpha: f32,
    pub stainsize: f32,
    pub angle: f32,
    pub spin: f32,
    /// pblend_t, porientation_t (whole ints: QuakeC may pass anything, and only their low bytes are kept)
    pub blend: c_int,
    pub orientation: c_int,
    /// ptype_t
    pub kind: u8,
    pub qualityreduction: bool,
}

pub const PLAIN: New = New {
    sortorigin: [0.0; 3],
    org: [0.0; 3],
    vel: [0.0; 3],
    color: [0; 2],
    tex: TEX_PARTICLE,
    size: 1.0,
    sizeincrease: 0.0,
    alpha: 255.0,
    alphafade: 0.0,
    gravity: 0.0,
    bounce: 0.0,
    airfriction: 0.0,
    liquidfriction: 0.0,
    originjitter: 0.0,
    velocityjitter: 0.0,
    lifetime: 0.0,
    stretch: 1.0,
    staincolor: [-1; 2],
    staintex: -1,
    stainalpha: 1.0,
    stainsize: 1.0,
    angle: 0.0,
    spin: 0.0,
    blend: ALPHA,
    orientation: BILLBOARD,
    kind: PT_ALPHASTATIC,
    qualityreduction: true,
};

/// both colors by random weights that add up to 256, times 256
#[inline(always)]
unsafe fn mix(c: [c_int; 2]) -> [c_int; 3] {
    let b = lhrandom(0.5, 256.0) as c_int;
    let a = 256 - b;
    [16, 8, 0].map(|s| (c[0] >> s & 0xFF) * a + (c[1] >> s & 0xFF) * b)
}

/// the color of a particle or decal from its two
#[inline(always)]
pub(super) unsafe fn mix_color(c: [c_int; 2]) -> [u8; 3] {
    mix(c).map(|v| (v >> 8) as u8)
}

#[cold]
fn linear(c: [u8; 3]) -> [u8; 3] {
    c.map(|c| (linear_from_srgb(c) * 255.0 + 0.5).floor() as u8)
}

/// Spawns a particle; null if particles are off or there is no room.
#[inline]
pub unsafe fn new_particle(e: &Env, n: &New, tint: Option<&[f32; 4]>) -> *mut particle_t {
    if !on(e.particles_on) {
        return null_mut();
    }
    let slots = *e.particles;
    let max = *e.max_particles;
    let mut i = *e.free_particle;
    while i < max && (*slots.offset(i as isize)).typeindex != 0 {
        i += 1;
    }
    if i >= max {
        *e.free_particle = i;
        return null_mut();
    }
    *e.free_particle = i + 1;
    if *e.num_particles < i + 1 {
        *e.num_particles = i + 1;
    }
    let part = slots.offset(i as isize);

    let lifetime = if n.lifetime == 0.0 { n.alpha / if 1.0 < n.alphafade { 1.0 } else { n.alphafade } } else { n.lifetime };
    let orientation = if n.orientation == HBEAM || n.orientation == VBEAM {
        // full height of the texture?
        let [_, t1, _, t2] = e.texcoords(n.tex);
        if t1 == 0.0 && t2 == 1.0 { VBEAM } else { HBEAM }
    } else {
        n.orientation
    };
    let mut color = mix_color(n.color);
    if *e.srgb {
        color = linear(color);
    }
    let staincolor = if n.staincolor[0] >= 0 && n.staincolor[1] >= 0 {
        let s = mix(n.staincolor);
        // 0x808080 keeps the color
        core::array::from_fn(|k| {
            let c = if n.blend == INVMOD { 255 - color[k] } else { color[k] };
            (s[k] * c as c_int / 0x8000).min(0xFF) as u8
        })
    } else {
        color // -1 is shorthand for the particle's own color
    };
    let (mut alpha, mut alphafade, mut stainalpha) = (n.alpha, n.alphafade, n.alpha * n.stainalpha);
    if let Some(t) = tint {
        // invmod is immune to tinting
        if n.blend != INVMOD {
            for k in 0..3 {
                color[k] = cvt(color[k] as f32 * t[k]) as u8;
            }
        }
        alpha *= t[3];
        alphafade *= t[3];
        stainalpha *= t[3];
    }
    let v = in_sphere();
    let time = e.now();
    *part = particle_t {
        sortorigin: n.sortorigin,
        org: core::array::from_fn(|k| n.org[k] + n.originjitter * v[k]),
        vel: core::array::from_fn(|k| n.vel[k] + n.velocityjitter * v[k]),
        size: n.size,
        alpha,
        stretch: n.stretch,
        stainsize: n.size * n.stainsize,
        stainalpha,
        sizeincrease: n.sizeincrease,
        alphafade,
        time2: 0.0,
        bounce: n.bounce,
        gravity: n.gravity,
        airfriction: n.airfriction,
        liquidfriction: n.liquidfriction,
        delayedspawn: time as f32,
        die: (time + lifetime as f64) as f32,
        angle: cvt(n.angle) as i16,
        spin: cvt(n.spin) as i16,
        color,
        qualityreduction: n.qualityreduction as u8,
        typeindex: n.kind,
        blendmode: n.blend as u8,
        orientation: orientation as u8,
        texnum: n.tex as u8,
        staincolor,
        staintexnum: n.staintex as i8,
    };
    if n.kind == PT_RAIN {
        rain(e, n, part, lifetime);
    } else if n.kind == PT_EXPLODE || n.kind == PT_EXPLODE2 {
        (*part).time2 = (rand() & 3) as f32; // progresses the color ramp
    }
    part
}

/// Makes a raindrop a simple spark that ends where it will hit something, and spawns its splash there for that time.
#[inline(never)]
unsafe fn rain(e: &Env, n: &New, part: *mut particle_t, lifetime: f32) {
    let time = e.now();
    let part = &mut *part;
    part.typeindex = PT_SPARK;
    part.bounce = 0.0;
    let end: [f32; 3] = core::array::from_fn(|k| part.org[k] + lifetime * part.vel[k]);
    let mut trace = MaybeUninit::<trace_t>::uninit();
    (e.traceline)(part.org.as_ptr(), end.as_ptr(), SUPERCONTENTS_SOLID | SUPERCONTENTS_LIQUIDS, false, trace.as_mut_ptr(), null_mut());
    let trace = trace.assume_init_ref();
    part.die = (time + lifetime as f64 * trace.fraction) as f32;
    let normal = trace.plane.__bindgen_anon_1.normal;
    let splash = New {
        sortorigin: end,
        org: core::array::from_fn(|k| (trace.endpos[k] + normal[k] as f64) as f32),
        color: n.color,
        blend: ADD,
        qualityreduction: n.qualityreduction,
        ..PLAIN
    };
    let delay = part.die as f64 - time;
    let wait = |p: *mut particle_t, until: f32| {
        if let Some(p) = p.as_mut() {
            p.delayedspawn = until;
            p.die = (p.die as f64 + delay) as f32;
        }
        !p.is_null()
    };
    let ring = New {
        kind: PT_RAINDECAL,
        tex: TEX_RAINSPLASH,
        size: part.size,
        sizeincrease: part.size * 20.0,
        alpha: part.alpha,
        alphafade: (part.alpha as f64 / 0.4) as f32,
        vel: normal,
        orientation: ORIENTED,
        ..splash
    };
    if !wait(new_plain(e, &ring), part.die) {
        return;
    }
    let drop = New {
        kind: PT_SPARK,
        size: 0.25,
        alpha: part.alpha * 2.0,
        alphafade: part.alpha * 4.0,
        gravity: 1.0,
        bounce: 0.1,
        vel: [normal[0] * 16.0, normal[1] * 16.0, ((normal[2] * 16.0) as f64 + *e.gravity as f64 * 0.04) as f32],
        velocityjitter: 32.0,
        orientation: SPARK,
        ..splash
    };
    for _ in rand() & 7..10 {
        wait(new_plain(e, &drop), part.die);
    }
}

/// new_particle without a tint, out of line: for the many places that spawn few
#[inline(never)]
pub unsafe fn new_plain(e: &Env, n: &New) -> *mut particle_t {
    new_particle(e, n, None)
}

/// what CL_NewQuakeParticle passes on: a square like Quake's or a disc like GLQuake's
pub unsafe fn quake(e: &Env) -> New {
    New { tex: if (*e.quake).integer == 2 { TEX_SQUARE } else { TEX_PARTICLE }, size: 0.8, ..PLAIN }
}

/// CL_ImmediateBloodStain: a splash where the blood starts, which makes monsters bloody where they are shot
pub unsafe fn immediate_blood_stain(e: &Env, part: &particle_t) {
    if !on(e.decals) {
        return;
    }
    const BYTE: f32 = 1.0 / 255.0;
    let dir = v4::normalize(v4::V4::load3(part.vel.as_ptr())).xyz();
    let splat = |[r, g, b]: [f32; 3], a: f32, tex: c_int, size: f32| {
        let [s1, t1, s2, t2] = e.texcoords(tex);
        (e.splat)(part.org.as_ptr(), dir.as_ptr(), r, g, b, a * BYTE, s1, t1, s2, t2, size)
    };
    if part.staintexnum >= 0 {
        splat(part.staincolor.map(|c| 1.0 - c as f32 * BYTE), part.stainalpha, part.staintexnum as c_int, part.stainsize);
    }
    if part.typeindex == PT_BLOOD {
        splat(part.color.map(|c| c as f32 * BYTE), part.alpha, one_of_8(TEX_BLOODDECAL), part.size * 2.0);
    }
}

/// CL_NewParticle
///
/// # Safety
/// `e` as in cl_particles.c, `tint` null or 4 floats
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_new(e: &Env, n: &New, tint: *const f32) -> *mut particle_t {
    new_particle(e, n, (tint as *const [f32; 4]).as_ref())
}

/// velocity and position of a particle that comes from anywhere in two boxes, in the order of CL_NewParticle's
/// arguments (from the last one): velocity, then position
#[inline]
pub unsafe fn from_boxes(org: &[[f32; 3]; 2], vel: &[[f32; 3]; 2]) -> ([f32; 3], [f32; 3]) {
    let v = super::random::in_box_zyx(&vel[0], &vel[1]);
    let o = super::random::in_box_zyx(&org[0], &org[1]);
    (o, v)
}

/// lhrandom(a, b) as a float argument
#[inline(always)]
pub unsafe fn pick(a: f32, b: f32) -> f32 {
    between(a, b) as f32
}
