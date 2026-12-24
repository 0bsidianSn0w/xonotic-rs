// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_main.c (CL_AllocLightFlash, CL_DecayLightFlashes, CL_RelinkLightFlashes) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Light flashes (muzzles, explosions, and what QuakeC adds), and the brightness of the light styles.

use super::*;
use crate::clents::boundd;
use crate::cltrace::c_int as float_to_int;
use crate::msg::write::c_int_f64;
use crate::sys::{dlight_t, lightstyle_t};
use core::ptr::{addr_of, addr_of_mut};

extern "C" {
    fn atof(s: *const c_char) -> f64;
}

/// CL_AllocLightFlash: a light that fades by `decay` units of its radius a second, for `lifetime` seconds.
///
/// # Safety
/// `cl` is the client's state, `matrix` a matrix, `cubemapname` null or a string.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_cl_alloc_lightflash(cl: *mut client_state_t, ent: *mut entity_render_t, m: *const matrix4x4_t, radius: f32, color: *const [f32; 3], decay: f32, lifetime: f32, cubemapname: *const c_char, style: c_int, shadow: c_int, corona: f32, scales: *const [f32; 4], flags: c_int) {
    let lights = (*cl).dlights;
    // one that has gone out
    let Some(i) = (0..(*cl).max_dlights.max(0) as usize).find(|&i| (*lights.add(i)).radius == 0.0) else { return };
    let dl = lights.add(i);
    core::ptr::write_bytes(dl, 0, 1);
    (*cl).num_dlights = (*cl).num_dlights.max(i as c_int + 1);

    let mut m = *matrix(&*m);
    m.scale_rotation(1.0 / m.scale());
    let mut origin = m.origin();
    xrs_clmain_nonsolid(origin.as_mut_ptr());
    for (row, x) in m.m.iter_mut().zip(origin) {
        row[3] = x;
    }
    *(addr_of_mut!((*dl).matrix) as *mut Matrix4x4) = m;

    let dl = &mut *dl;
    dl.origin = origin;
    dl.ent = ent;
    dl.radius = radius;
    dl.initialradius = radius;
    dl.color = *color;
    dl.initialcolor = *color;
    // a part of the light, not units
    dl.decay = decay / radius;
    dl.intensity = 1.0;
    dl.die = if lifetime != 0.0 { ((*cl).time + lifetime as f64) as f32 } else { 0.0 };
    if !cubemapname.is_null() {
        // (the last byte stays 0)
        for (n, c) in dl.cubemapname[..63].iter_mut().enumerate() {
            *c = *cubemapname.add(n);
            if *c == 0 {
                break;
            }
        }
    }
    dl.style = style;
    dl.shadow = shadow;
    dl.corona = corona;
    dl.flags = flags;
    [dl.coronasizescale, dl.ambientscale, dl.diffusescale, dl.specularscale] = *scales;
}

/// CL_DecayLightFlashes
///
/// # Safety
/// `cl` is the client's state.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_decay_lightflashes(cl: *mut client_state_t, radius: bool, brightness: bool) {
    let cl = &mut *cl;
    let time = boundd(0.0, cl.time - cl.oldtime, 0.1) as f32;
    let count = core::mem::take(&mut cl.num_dlights).max(0) as usize;
    if count == 0 {
        return;
    }
    let lights: &mut [dlight_t] = core::slice::from_raw_parts_mut(cl.dlights, count);
    for (i, dl) in lights.iter_mut().enumerate() {
        if dl.radius == 0.0 {
            continue;
        }
        dl.intensity -= time * dl.decay;
        if cl.time < dl.die as f64 && dl.intensity > 0.0 {
            dl.radius = if radius { dl.initialradius * dl.intensity } else { dl.initialradius };
            dl.color = if brightness { dl.initialcolor.map(|c| c * dl.intensity) } else { dl.initialcolor };
            cl.num_dlights = i as c_int + 1;
        } else {
            dl.radius = 0.0;
        }
    }
}

/// CL_RelinkLightFlashes: the flashes into the scene, and the brightness of each light style
///
/// # Safety
/// `f` is filled in from the client.
pub(super) unsafe fn relink(f: &Frame) {
    let (cl, scene) = (f.ent.cl, f.scene);
    if f.has(FRAME_DYNAMICLIGHTS) {
        for i in 0..(*cl).num_dlights.max(0) as usize {
            if !Scene::room_for_light(scene) {
                break;
            }
            let dl = (*cl).dlights.add(i);
            if (*dl).radius == 0.0 {
                continue;
            }
            let mut m = *matrix(&(*dl).matrix);
            m.scale_rotation((*dl).radius as f64);
            // (not one of the scene's: the fading of its corona goes on from frame to frame)
            let light = addr_of_mut!((*dl).rtlight);
            let scales = [(*dl).coronasizescale, (*dl).ambientscale, (*dl).diffusescale, (*dl).specularscale];
            xrs_clmain_rtlight(light, c_matrix(&m), (*dl).color.as_ptr(), (*dl).style, (*dl).cubemapname.as_ptr(), 0, (*dl).shadow, (*dl).corona, &scales, (*dl).flags);
            (*scene).lights[(*scene).numlights as usize] = light;
            (*scene).numlights += 1;
        }
    }

    let count = ((*cl).max_lightstyle.max(0) as usize).min(MAX_LIGHTSTYLES);
    let rtvalues = &mut (*addr_of_mut!((*scene).rtlightstylevalue))[..count];
    let values = &mut (*addr_of_mut!((*scene).lightstylevalue))[..count];
    if (*cl).lightstyle.is_null() {
        rtvalues.fill(1.0);
        values.fill(256);
        return;
    }
    let styles = core::slice::from_raw_parts((*cl).lightstyle, count);
    let lerp = f.has(FRAME_LERPSTYLES);
    // ten steps a second
    let time = ((*cl).time * 10.0) as f32;
    let step = c_int_f64((time as f64).floor());
    let frac = time - step as f32;
    // the fraction of a step is only an issue for a negative time
    let whole = ((float_to_int(time) as f32 - time) as f64) < 0.01;
    for ((s, rtvalue), value) in styles.iter().zip(rtvalues).zip(values) {
        // most aren't in use
        if s.length == 0 {
            *rtvalue = 1.0;
            *value = 256;
            continue;
        }
        // "=value" is steady
        if s.map[0] == b'=' as c_char {
            *rtvalue = atof(addr_of!(s.map[1])) as f32;
            if lerp || whole {
                *value = to_u16(*rtvalue);
            }
            continue;
        }
        // 'm' is normal light, 'a' none, 'z' double
        let k = letter(s, step.wrapping_rem(s.length));
        let l = letter(s, step.wrapping_sub(1).wrapping_rem(s.length));
        let mix = (k as f32 * frac) + (l as f32 * (1.0 - frac));
        // the lights are always interpolated. For lightmaps that means updating them each frame, so it's an option
        *rtvalue = mix * (22.0 / 256.0);
        *value = if lerp { to_u16(mix * 22.0) } else { k.wrapping_mul(22) as u16 };
    }
}

/// C's (unsigned short) of a float: by way of an int
#[inline(always)]
fn to_u16(f: f32) -> u16 {
    float_to_int(f) as u16
}

/// The brightness at a step of a style, 0 being 'a'.
#[inline(always)]
fn letter(s: &lightstyle_t, i: c_int) -> c_int {
    // In the first tenth of a second the last step is -1, and the C reads what is in front of the text: the length.
    let c = if i >= 0 {
        s.map.get(i as usize).copied().unwrap_or(0)
    } else if i >= -4 {
        s.length.to_ne_bytes()[(i + 4) as usize] as c_char
    } else {
        0
    };
    c as c_int - b'a' as c_int
}
