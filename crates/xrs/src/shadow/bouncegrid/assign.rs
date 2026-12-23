// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c (R_Shadow_BounceGrid_AssignPhotons_Task) and engine/mathlib.c (Math_rand64) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! How many photons each light shoots, and in which directions.

use super::super::simd::c_int64;
use super::super::visible::{can_see_box, CanSee, SeeSettings};
use super::*;
use crate::sys::{dlight_t, model_t};

/// What `xrs_bouncegrid_assignphotons` reads (`xrs_bouncegrid_assign_t`).
#[repr(C)]
pub struct Assign {
    /// the world lights (`dlight_t`)
    pub worldlights: *const memexpandablearray_t,
    /// the dynamic lights
    pub lights: *const *mut rtlight_t,
    /// the world, may be null
    pub world: *mut model_t,
    pub leafvisible: *const u8,
    pub view: *const View,
    /// brightness of the light styles, MAX_LIGHTSTYLES of them
    pub stylevalue: *const [f32; 256],
    /// the refractive index of the material at a point
    pub refractiveindex: unsafe extern "C" fn(*const f32) -> f32,
    pub realtime: f64,
    pub numlights: i32,
    /// LIGHTFLAG_* of the world lights in use
    pub lightflag: i32,
    pub intensityscale: f32,
    /// r_shadow_bouncegrid is 2
    pub styled: i32,
    /// r_shadow_debuglight: only this world light, if not negative
    pub debuglight: i32,
    pub trippy: i32,
    /// r_shadow_culllights_trace
    pub cullbytrace: i32,
    pub see: SeeSettings,
    pub cansee: CanSee,
}
#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Assign>() == 144 && offset_of!(Assign, realtime) == 56 && offset_of!(Assign, see) == 92 && offset_of!(Assign, cansee) == 120);
};

/// `Math_rand64` and `Math_crandomf`: Lehmer's generator with 128 bits of state, most significant 32 first
struct Lehmer(u128);

impl Lehmer {
    /// `Math_RandomSeed_FromInts`; the state must be odd
    fn new(s: [u32; 4]) -> Lehmer {
        Lehmer(s.iter().fold(0, |v, &x| v << 32 | x as u128) | 1)
    }
    /// -1 to 1
    #[inline(always)]
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(0x12e15e35_b500f16e_2e714eb2_b37916a5);
        // the two low words, swapped
        let n = (self.0 as u64).rotate_left(32) as i64;
        n as f32 * (0.5 / 2147483648.0 / 2147483648.0)
    }
}

/// `lhcheeserandom(seed, -1, 1)`
#[inline(always)]
fn cheese(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(987211) ^ (*seed >> 13) ^ 914867;
    ((*seed as f64 + 0.5) / 4294967296.0 * 2.0 + -1.0) as f32
}

/// random points in a cube until one is in the unit sphere
#[inline(always)]
fn in_sphere(mut next: impl FnMut() -> f32) -> Vec3 {
    loop {
        let v = [next(), next(), next()];
        if !(dot(&v, &v) > 1.0) {
            return v;
        }
    }
}

/// `max(0.0000001f, energyperphoton)`
fn photon_scale(energy: f32) -> f32 {
    1.0 / max(0.0000001, energy)
}

/// R_Shadow_BounceGrid_AssignPhotons_Task: sets `bouncegrid_*` of all lights and appends the photons to shoot to
/// `state.photons`. Returns in `counts` how many lights shoot and how many photons they wanted to.
///
/// # Safety
/// `state` and `a` valid with everything they point to, `state.photons` with room for `settings.maxphotons`. The
/// photons, their number, the lights and `counts` are not in use elsewhere while this runs.
#[no_mangle]
pub unsafe extern "C" fn xrs_bouncegrid_assignphotons(state: *mut State, a: *const Assign, counts: *mut [i32; 2]) {
    let a = &*a;
    let settings = (*state).settings;
    let dynamic = if settings.staticmode { 0 } else { a.numlights.max(0) as usize };
    let dynamic = if dynamic == 0 { &[] } else { core::slice::from_raw_parts(a.lights, dynamic) };
    // the world lights first; None: a dynamic light, else its index
    let lights = || {
        let world = records::<dlight_t>(&*a.worldlights).map(|(i, l)| (Some((i, (*l).flags)), &raw mut (*l).rtlight));
        world.chain(dynamic.iter().map(|&l| (None, l)))
    };

    // how many photons each light would shoot, by its brightness and size
    let perenergy = photon_scale(settings.energyperphoton);
    let mut photoncount = 0.0f32;
    for (world, light) in lights() {
        let light = &mut *light;
        light.bouncegrid_photoncolor = [0.0; 3];
        light.bouncegrid_photons = 0.0;
        light.bouncegrid_hits = 0;
        light.bouncegrid_traces = 0;
        light.bouncegrid_effectiveradius = 0.0;
        if let Some((index, flags)) = world {
            if flags & a.lightflag == 0 {
                continue;
            }
            if settings.staticmode {
                // styled lights tend to change, so they are no use in a static grid
                if light.style > 0 && a.styled == 0 {
                    continue;
                }
            } else if a.debuglight >= 0 && index as i32 != a.debuglight {
                continue;
            }
        }
        let scales = light.ambientscale + light.diffusescale + light.specularscale;
        let mut w = a.intensityscale * scales;
        if !settings.staticmode && !worth_shooting(a, light, light.radius * settings.lightradiusscale, w) {
            continue;
        }
        // lights without light can be coronas
        if light.radius == 0.0 || dot(&light.color, &light.color) == 0.0 {
            continue;
        }
        w *= usize::try_from(light.style).ok().and_then(|s| (*a.stylevalue).get(s)).copied().unwrap_or(1.0);
        light.bouncegrid_photoncolor = scale(&light.color, w);
        let c = &light.bouncegrid_photoncolor;
        if dot(c, c) == 0.0 {
            continue;
        }
        // the number doesn't depend on the light style, so that the random directions stay the same
        let mut intensity = (length(&light.color) * scales as f64) as f32;
        if world.is_none() {
            intensity *= settings.dlightparticlemultiplier;
        }
        light.bouncegrid_photons = intensity * light.radius * light.radius * perenergy;
        photoncount += light.bouncegrid_photons;
        light.bouncegrid_photoncolor = scale(c, settings.particleintensity * settings.energyperphoton);
    }

    // if that's too many, all lights shoot fewer but brighter ones
    let (mut fewer, mut brighter) = (1.0f32, 1.0f32);
    if photoncount > settings.maxphotons as f32 {
        fewer = settings.maxphotons as f32 / photoncount;
        brighter = 1.0 / fewer;
    }
    for (_, light) in lights() {
        (*light).bouncegrid_photons *= fewer;
        (*light).bouncegrid_photoncolor = scale(&(*light).bouncegrid_photoncolor, brighter);
    }

    // seeds that change all the time, unless a seed was set
    let mut cheeseseed = (a.realtime * 1000.0) as i64 as u32;
    let mut lehmer = Lehmer::new([0, 0, 0, cheeseseed]);
    let mut num = (*state).numphotons;
    *counts = [0, 0];
    for (_, light) in lights() {
        let light = &*light;
        let shoot = c_int64((light.bouncegrid_photons as f64).floor());
        let color = light.bouncegrid_photoncolor;
        if shoot == 0 || dot(&color, &color) <= 0.0 {
            continue;
        }
        let radius = light.radius * settings.lightradiusscale;
        (*counts)[0] += 1;
        (*counts)[1] = (*counts)[1].wrapping_add(shoot);
        let origin = light.shadoworigin;
        let mut photon = Photon {
            start: origin,
            end: [0.0; 3],
            color,
            // bounces stop below this fraction of the brightness
            bounceminimumintensity2: (length(&color) * settings.bounceminimumintensity2 as f64) as f32,
            startrefractiveindex: (a.refractiveindex)(origin.as_ptr()),
            numpaths: 0,
            paths: [Path { start: [0.0; 3], end: [0.0; 3], color: [0.0; 3] }; MAX_PATHS],
        };
        if settings.rng_seed >= 0 {
            let u = [origin[0].to_bits(), origin[1].to_bits(), origin[2].to_bits(), 1.0f32.to_bits()];
            if settings.rng_type == 1 {
                cheeseseed = u[0] ^ u[1] ^ u[2] ^ u[3] ^ settings.rng_seed as u32;
            } else {
                // shifted because the state is made odd
                lehmer = Lehmer::new([u[0], u[1], u[2], u[3] ^ (settings.rng_seed as u32) << 1]);
            }
        }
        for _ in 0..shoot {
            if num >= settings.maxphotons {
                break;
            }
            let mut dir = if settings.rng_type == 1 { in_sphere(|| cheese(&mut cheeseseed)) } else { in_sphere(|| lehmer.next()) };
            if settings.normalizevectors {
                // spread over the sphere's surface, not its inside
                dir = normalize(&dir);
            }
            photon.end = ma(&origin, radius, &dir);
            // all but the paths, which are not set yet
            core::ptr::copy_nonoverlapping(&raw const photon as *const u8, (*state).photons.add(num as usize) as *mut u8, core::mem::offset_of!(Photon, paths));
            num += 1;
        }
    }
    (*state).numphotons = num;
}

/// Whether a dynamic light can be seen: its box (enlarged for bounces) in a visible leaf, on screen and reached by a
/// trace lately; `w` is its brightness.
unsafe fn worth_shooting(a: &Assign, light: &mut rtlight_t, radius: f32, w: f32) -> bool {
    let mins = light.shadoworigin.map(|v| v - radius);
    let maxs = light.shadoworigin.map(|v| v + radius);
    if !a.world.is_null() {
        if let Some(touches) = (*a.world).brush.BoxTouchingVisibleLeafs {
            if touches(a.world, a.leafvisible, mins.as_ptr(), maxs.as_ptr()) == 0 {
                return false;
            }
        }
    }
    let view = &*a.view;
    if a.cullbytrace != 0 {
        // R_Shadow_PrepareLight does the same with the same timer
        let samples = if light.trace_timer == 0.0 { a.see.tempsamples } else { a.see.samples };
        if light.trace_timer != a.realtime && can_see_box(&a.cansee, samples, &a.see, &view.origin, &light.cullmins, &light.cullmaxs) {
            light.trace_timer = a.realtime;
        }
        if a.realtime - light.trace_timer > a.see.delay as f64 {
            return false;
        }
    }
    (a.trippy != 0 || !cull_box(&mins, &maxs, view.planes(), FRUSTUM_NEAR)) && w * dot(&light.color, &light.color) != 0.0
}
