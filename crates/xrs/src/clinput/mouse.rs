// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_input.c (CL_Input) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Mouse movement of one frame (`mouse_x`, `mouse_y`, in pixels) before the sensitivity: three kinds of acceleration, all
//! off by default, and a filter. The sums and products are floats, one exponential is a double, as in the C.

use super::*;

/// The m_accelerate part: scales the movement by functions of the mouse speed.
///
/// # Safety
/// The engine's globals behind `env`.
pub(super) unsafe fn accelerate(env: &Env) {
    let (x, y) = (env.mouse_x, env.mouse_y);
    let scale = |f: f32| {
        *x *= f;
        *y *= f;
    };
    let frametime = (*env.client).realframetime;
    let accelerate = env.m_accelerate().value;

    let distance = (*x * *x + *y * *y).sqrt();
    let speed = (distance as f64 / frametime) as f32;
    let filter = env.m_accelerate_filter().value;
    let f = if filter > 0.0 { boundd(0.0, frametime / filter as f64, 1.0) as f32 } else { 1.0 };
    let average = speed * f + (*env.mouse).averagespeed * (1.0 - f);
    (*env.mouse).averagespeed = average;

    // a linear slope between two speeds
    if accelerate != 1.0 {
        let minspeed = env.m_accelerate_minspeed().value;
        let mi = maxf(1.0, minspeed);
        let ma = maxf(minspeed + 1.0, env.m_accelerate_maxspeed().value);
        scale(if average <= mi {
            1.0
        } else if average >= ma {
            accelerate
        } else {
            (average - mi) / (ma - mi) * (accelerate - 1.0) + 1.0
        });
    }

    // Quake Live's power function. It replaces the sensitivity, which is multiplied later, so it is divided out here
    let strength = env.m_accelerate_power_strength().value;
    if strength != 0.0 {
        let mut accelsens = 1.0f32;
        let adjusted = (average * 0.001 - env.m_accelerate_power_offset().value) * strength;
        let inv_sensitivity = 1.0 / env.sensitivity().value;
        if adjusted > 0.0 {
            let power = env.m_accelerate_power().value;
            if power > 1.0 {
                accelsens += ((power - 1.0) * adjusted.ln()).exp() * inv_sensitivity;
            } else {
                accelsens += inv_sensitivity;
            }
        }
        let cap = env.m_accelerate_power_senscap().value;
        if cap > 0.0 && accelsens > cap * inv_sensitivity {
            accelsens = cap * inv_sensitivity;
        }
        scale(accelsens);
    }

    // from 1 towards the cap
    let (strength, cap) = (env.m_accelerate_natural_strength().value, env.m_accelerate_natural_accelsenscap().value);
    if strength > 0.0 && cap >= 0.0 {
        let mut accelsens = 1.0f32;
        let adjusted = average * 0.001 - env.m_accelerate_natural_offset().value;
        if adjusted > 0.0 && cap != 1.0 {
            let cap = cap - 1.0;
            let rest = (-((adjusted * strength) as f64 / (cap as f64).abs())).exp();
            accelsens = (accelsens as f64 + (cap as f64 - cap as f64 * rest)) as f32;
        }
        scale(accelsens);
    }
}

/// m_filter (the average with the frame before), and no movement at all right after the mouse was grabbed or let go
///
/// # Safety
/// The engine's globals behind `env`.
pub(super) unsafe fn filter(env: &Env) {
    let old = &mut (*env.mouse).old;
    let new = [*env.mouse_x, *env.mouse_y];
    if env.m_filter().integer != 0 {
        *env.mouse_x = ((new[0] + old[0]) as f64 * 0.5) as f32;
        *env.mouse_y = ((new[1] + old[1]) as f64 * 0.5) as f32;
    }
    *old = new;
    if *env.ignoremousemoves != 0 {
        *env.ignoremousemoves -= 1;
        *old = [0.0; 2];
        *env.mouse_x = 0.0;
        *env.mouse_y = 0.0;
    }
}
