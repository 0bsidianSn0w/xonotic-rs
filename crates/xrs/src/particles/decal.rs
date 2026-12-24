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

//! Decals: CL_SpawnDecalParticleForSurface and CL_SpawnDecalParticleForPoint.

use super::env::{on, Env};
use super::spawn::mix_color;
use super::random::in_sphere;
use super::*;
use crate::q3load::geometry::linear_from_srgb;
use core::mem::MaybeUninit;

const SUPERCONTENTS_SOLID: c_int = 1;
const SUPERCONTENTS_SKY: c_int = 16;
const Q3SURFACEFLAG_NOMARKS: c_int = 32;

/// how a decal looks
#[derive(Clone, Copy)]
pub struct Decal {
    pub color: [c_int; 2],
    pub tex: c_int,
    pub size: f32,
    pub alpha: f32,
}

/// a decal on the entity a trace hit
pub unsafe fn on_surface(e: &Env, hitent: c_int, org: &[f32; 3], normal: &[f32; 3], d: &Decal) {
    if !on(e.decals) || !(e.allowdecals)(hitent) {
        return;
    }
    const BYTE: f32 = 1.0 / 255.0;
    let color = mix_color(d.color);
    let [r, g, b] = if *e.srgb { color.map(linear_from_srgb) } else { color.map(|c| c as f32 * BYTE) };
    let [s1, t1, s2, t2] = e.texcoords(d.tex);
    (e.splat)(org.as_ptr(), normal.as_ptr(), r, g, b, d.alpha * BYTE, s1, t1, s2, t2, d.size);
}

/// a decal on the closest surface that 32 random traces of up to `maxdist` find
pub unsafe fn at_point(e: &Env, org: &[f32; 3], maxdist: f32, d: &Decal) {
    let mut best = 10.0f32;
    let mut hit = (0, [0.0; 3], [0.0; 3]);
    let mut trace = MaybeUninit::<trace_t>::uninit();
    for _ in 0..32 {
        let dir = in_sphere();
        let end: [f32; 3] = core::array::from_fn(|k| org[k] + maxdist * dir[k]);
        let mut hitent: c_int = 0;
        (e.traceline)(org.as_ptr(), end.as_ptr(), SUPERCONTENTS_SOLID | SUPERCONTENTS_SKY, true, trace.as_mut_ptr(), &mut hitent);
        let t = trace.assume_init_ref();
        // the closest one that doesn't end up hitting a NOMARKS surface (sky for example)
        if best as f64 > t.fraction && t.hitq3surfaceflags & Q3SURFACEFLAG_NOMARKS == 0 {
            best = t.fraction as f32;
            hit = (hitent, t.endpos.map(|f| f as f32), t.plane.__bindgen_anon_1.normal);
        }
    }
    if best < 1.0 {
        on_surface(e, hit.0, &hit.1, &hit.2, d);
    }
}

/// CL_SpawnDecalParticleForSurface
///
/// # Safety
/// `e` as in cl_particles.c, `org` and `normal` 3 floats, `hitent` an entity
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_decal(e: &Env, hitent: c_int, org: &[f32; 3], normal: &[f32; 3], color1: c_int, color2: c_int, tex: c_int, size: f32, alpha: f32) {
    on_surface(e, hitent, org, normal, &Decal { color: [color1, color2], tex, size, alpha });
}

/// CL_SpawnDecalParticleForPoint
///
/// # Safety
/// `e` as in cl_particles.c, `org` 3 floats
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_decal_point(e: &Env, org: &[f32; 3], maxdist: f32, size: f32, alpha: f32, tex: c_int, color1: c_int, color2: c_int) {
    at_point(e, org, maxdist, &Decal { color: [color1, color2], tex, size, alpha });
}
