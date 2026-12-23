// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c (R_Shadow_BounceGrid_TracePhotons_Shot) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The path of a photon: from surface to surface, split in two where it is both reflected and refracted.

use super::*;
use crate::sys::trace_t;

/// What `xrs_bouncegrid_tracephoton` needs besides the state (`xrs_bouncegrid_tracer_t`).
#[repr(C)]
pub struct Tracer {
    pub state: *const State,
    pub view: *const View,
    /// traces a line and sets the trace
    pub trace: unsafe extern "C" fn(start: *const f32, end: *const f32, out: *mut trace_t),
    /// the refractive index of the material at a point
    pub refractiveindex: unsafe extern "C" fn(*const f32) -> f32,
    /// don't record paths out of view (dynamic grids with r_shadow_bouncegrid_dynamic_culllightpaths)
    pub cullpaths: i32,
    pub trippy: i32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<Tracer>() == 40);

const MATERIALFLAG_ALPHA: i32 = 0x2;
const MATERIALFLAG_ALPHATEST: i32 = 0x800;
const MATERIALFLAG_WATERSHADER: i32 = 0x40000;
const MATERIALFLAG_REFRACTION: i32 = 0x80000;

/// a line for a photon to follow
struct Shot {
    start: Vec3,
    end: Vec3,
    color: Vec3,
    /// of the material it starts in
    refractiveindex: f32,
    bounces: i32,
}

/// Follows a photon and records its paths.
///
/// # Safety
/// `t` valid with what it points to; `photon` valid and not in use elsewhere. Can run on several threads for different
/// photons if the callbacks can.
#[no_mangle]
pub unsafe extern "C" fn xrs_bouncegrid_tracephoton(t: *const Tracer, photon: *mut Photon) {
    let (t, p) = (&*t, &mut *photon);
    let settings = &(*t.state).settings;
    let shot = Shot { start: p.start, end: p.end, color: p.color, refractiveindex: p.startrefractiveindex, bounces: settings.maxbounce };
    shoot(t, settings, p, shot);
}

unsafe fn shoot(t: &Tracer, s: &Settings, p: &mut Photon, shot: Shot) {
    let mut trace = core::mem::MaybeUninit::<trace_t>::uninit();
    (t.trace)(shot.start.as_ptr(), shot.end.as_ptr(), trace.as_mut_ptr());
    let trace = trace.assume_init_ref();
    let hit = trace.endpos.map(|v| v as f32);

    if (shot.bounces == s.maxbounce || s.includedirectlighting) && (p.numpaths as usize) < MAX_PATHS && !(t.cullpaths != 0 && !s.staticmode && out_of_view(t, s, &shot.start, &hit)) {
        p.paths[p.numpaths as usize] = Path { start: shot.start, end: hit, color: shot.color };
        p.numpaths += 1;
    }
    if !(trace.fraction < 1.0) || shot.bounces <= 0 {
        return;
    }

    // the part of each color that is reflected and refracted, never more than all of it
    let normal: Vec3 = trace.plane.__bindgen_anon_1.normal;
    let mut reflect = [0.5f32; 3];
    let mut refract = [0.0f32; 3];
    let mut amount = 1.0f32;
    if !trace.hittexture.is_null() {
        let tex = &*trace.hittexture;
        let flags = tex.currentmaterialflags;
        let skin = tex.currentskinframe.as_ref();
        if let Some(f) = skin {
            reflect = [f.avgcolor[0], f.avgcolor[1], f.avgcolor[2]];
        }
        if tex.currentalpha < 1.0 && flags & (MATERIALFLAG_ALPHA | MATERIALFLAG_ALPHATEST) != 0 {
            amount *= tex.currentalpha;
            if let Some(f) = skin {
                amount *= f.avgcolor[3];
            }
        }
        let through = [tex.refractcolor4f[0], tex.refractcolor4f[1], tex.refractcolor4f[2]];
        if flags & MATERIALFLAG_WATERSHADER != 0 {
            let dir = normalize(&sub(&shot.start, &shot.end));
            let fresnel = min(1.0, 1.0 - dot(&dir, &normal));
            amount *= fresnel * fresnel * (tex.reflectmax - tex.reflectmin) + tex.reflectmin;
            refract = through;
        }
        if flags & MATERIALFLAG_REFRACTION != 0 {
            refract = through;
        }
        reflect = reflect.map(|v| min(v, 1.0));
        refract = refract.map(|v| min(v, 1.0));
    }
    let times = |a: &Vec3, b: &Vec3| -> Vec3 { [a[0] * b[0], a[1] * b[1], a[2] * b[2]] };
    let reflect = times(&scale(&reflect, s.particlebounceintensity * amount), &shot.color);
    let refract = times(&scale(&refract, 1.0 - amount), &shot.color);

    // both go on for the rest of the line, turned by the surface
    let rest = sub(&shot.end, &hit);
    // `VectorReflect`
    let turned = |r: f64| ma64(&rest, dot(&rest, &normal) as f64 * -(1.0 + r), &normal);
    if dot(&reflect, &reflect) >= p.bounceminimumintensity2 {
        let end = add(&hit, &turned(1.0));
        shoot(t, s, p, Shot { start: hit, end, color: reflect, refractiveindex: shot.refractiveindex, bounces: shot.bounces - 1 });
    }
    if dot(&refract, &refract) >= p.bounceminimumintensity2 {
        // from a little off the surface, so that it isn't hit again
        let start = ma(&hit, 0.0625, &normal);
        let index = (t.refractiveindex)(start.as_ptr());
        let ratio = index / shot.refractiveindex;
        let end = add(&start, &turned((-1.0 / ratio) as f64));
        shoot(t, s, p, Shot { start, end, color: refract, refractiveindex: index, bounces: shot.bounces - 1 });
    }
}

/// Whether the light along a path only reaches places off screen.
unsafe fn out_of_view(t: &Tracer, s: &Settings, a: &Vec3, b: &Vec3) -> bool {
    let mins: Vec3 = core::array::from_fn(|i| min(a[i], b[i]) - s.spacing[i] - s.lightpathsize);
    let maxs: Vec3 = core::array::from_fn(|i| max(a[i], b[i]) + s.spacing[i] + s.lightpathsize);
    t.trippy == 0 && cull_box(&mins, &maxs, (*t.view).planes(), FRUSTUM_NEAR)
}
