// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/view.c (V_FadeViewFlashs, V_CalcViewBlend, V_ParseDamage) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Color shifts: the tint of the screen from damage, items, power-ups, liquids and the server.

use super::*;

const CSHIFT_CONTENTS: usize = 0;
const CSHIFT_DAMAGE: usize = 1;
const CSHIFT_BONUS: usize = 2;
const CSHIFT_POWERUP: usize = 3;
const CSHIFT_VCSHIFT: usize = 4;
const STAT_HEALTH: usize = 0;
const STAT_ITEMS: usize = 15;
const IT_INVISIBILITY: c_int = 524288;
const IT_INVULNERABILITY: c_int = 1048576;
const IT_SUIT: c_int = 2097152;
const IT_QUAD: c_int = 4194304;
const SUPERCONTENTS_SLIME: c_int = 4;
const SUPERCONTENTS_LAVA: c_int = 8;
const SUPERCONTENTS_LIQUIDSMASK: c_int = 2 | SUPERCONTENTS_SLIME | SUPERCONTENTS_LAVA;

/// `xrs_viewblend_t`
#[repr(C)]
pub struct Blend {
    pub cl: *mut client_state_t,
    /// r_refdef.viewblend: the color and its strength
    pub viewblend: *mut [f32; 4],
    /// r_refdef.frustumscale_x and _y, both 1
    pub frustumscale: *mut [f32; 2],
    /// the color and strength (0 to 255) of the v_cshift command
    pub vcshift: *const [f32; 4],
    /// what the view is in
    pub supercontents: c_int,
    pub waterwarp: f32,
    pub polyblend: f32,
    pub deathfade: f32,
    pub transfusion: bool,
    pub srgb: bool,
}
const _: () = assert!(size_of::<Blend>() == 56 || cfg!(not(target_pointer_width = "64")));

/// The flash of damage taken (V_ParseDamage up to the view kick); the result is how strong it is.
///
/// # Safety
/// `cl` is the client's state.
#[no_mangle]
pub unsafe extern "C" fn xrs_v_damage(cl: *mut client_state_t, armor: c_int, blood: c_int) -> f32 {
    let cl = &mut *cl;
    let count = (blood as f64 * 0.5 + armor as f64 * 0.5) as f32;
    let count = if count < 10.0 { 10.0 } else { count };
    // the face of the status bar
    cl.faceanimtime = (cl.time + 0.2) as f32;
    let shift = &mut cl.cshifts[CSHIFT_DAMAGE];
    shift.percent += 3.0 * count;
    shift.alphafade = 150.0;
    if shift.percent < 0.0 {
        shift.percent = 0.0;
    }
    if shift.percent > 150.0 {
        shift.percent = 150.0;
    }
    shift.destcolor = if armor > blood {
        [200.0, 100.0, 100.0]
    } else if armor != 0 {
        [220.0, 50.0, 50.0]
    } else {
        [255.0, 0.0, 0.0]
    };
    count
}

/// V_FadeViewFlashs: damage and bonus fade
///
/// # Safety
/// `cl` is the client's state.
#[no_mangle]
pub unsafe extern "C" fn xrs_v_fade_flashes(cl: *mut client_state_t) {
    let cl = &mut *cl;
    // (a demo can go back in time)
    if cl.time <= cl.oldtime {
        return;
    }
    let time = cl.time - cl.oldtime;
    for shift in &mut cl.cshifts[CSHIFT_DAMAGE..=CSHIFT_BONUS] {
        shift.percent = (shift.percent as f64 - time * shift.alphafade as f64) as f32;
        if shift.percent <= 0.0 {
            shift.percent = 0.0;
        }
    }
}

fn bound(min: f32, x: f32, max: f32) -> f32 {
    crate::clents::boundf(min, x, max)
}

/// Image_LinearFloatFromsRGB
fn linear(c: f32) -> f32 {
    let c = c * (1.0 / 255.0);
    if c <= 0.04045 {
        c * (1.0 / 12.92)
    } else {
        (((c + 0.055) * (1.0 / 1.055)) as f64).powf(2.4f32 as f64) as f32
    }
}

/// V_CalcViewBlend, when connected: one color for all shifts
///
/// # Safety
/// `b` is filled in from the client.
#[no_mangle]
pub unsafe extern "C" fn xrs_v_blend(b: *const Blend) {
    let b = &*b;
    let cl = &mut *b.cl;
    let time = cl.time;
    let items = cl.stats[STAT_ITEMS];

    let contents = &mut cl.cshifts[CSHIFT_CONTENTS];
    cl.view_underwater = b.supercontents & SUPERCONTENTS_LIQUIDSMASK != 0;
    (contents.destcolor, contents.percent) = if cl.view_underwater {
        // the view sways
        let sway = |speed: f64| (1.0 - (((time * speed).sin() + 1.0) * 0.015) * b.waterwarp as f64) as f32;
        *b.frustumscale = [sway(4.7), sway(3.0)];
        let color = if b.supercontents & SUPERCONTENTS_LAVA != 0 {
            [255.0, 80.0, 0.0]
        } else if b.supercontents & SUPERCONTENTS_SLIME != 0 {
            [0.0, 25.0, 5.0]
        } else {
            [130.0, 80.0, 50.0]
        };
        (color, 75.0)
    } else {
        ([0.0; 3], 0.0)
    };

    if !b.transfusion {
        let powerup = &mut cl.cshifts[CSHIFT_POWERUP];
        let kinds = [(IT_QUAD, [0.0, 0.0, 255.0], 30.0), (IT_SUIT, [0.0, 255.0, 0.0], 20.0), (IT_INVISIBILITY, [100.0; 3], 100.0), (IT_INVULNERABILITY, [255.0, 255.0, 0.0], 30.0)];
        // (without any the color stays what it was)
        powerup.percent = 0.0;
        if let Some((_, color, percent)) = kinds.into_iter().find(|k| items & k.0 != 0) {
            powerup.destcolor = color;
            powerup.percent = percent;
        }
    }

    let [r, g, bl, percent] = *b.vcshift;
    cl.cshifts[CSHIFT_VCSHIFT].destcolor = [r, g, bl];
    cl.cshifts[CSHIFT_VCSHIFT].percent = percent;

    let mut color = [0.0f32; 3];
    let mut alpha = 0.0f32;
    for shift in &cl.cshifts {
        let a = bound(0.0, shift.percent * (1.0 / 255.0), 1.0);
        if a > 0.0 {
            for (c, d) in color.iter_mut().zip(shift.destcolor) {
                *c += a * (d - *c);
            }
            alpha = 1.0 - (1.0 - alpha) * (1.0 - a);
        }
    }
    // full strength, so that no black is blended in
    if alpha != 0.0 {
        let scale = 1.0 / alpha;
        color = color.map(|c| c * scale);
    }
    color = color.map(|c| bound(0.0, c, 255.0));
    alpha = bound(0.0, alpha * b.polyblend, 1.0);
    color = if b.srgb { color.map(linear) } else { color.map(|c| c * (1.0 / 256.0)) };

    // (these values of the health are what mods use for spectators and the like)
    let health = cl.stats[STAT_HEALTH];
    if health <= 0 && health != -666 && health != -2342 && b.deathfade > 0.0 {
        let step = time - cl.oldtime;
        cl.deathfade = (cl.deathfade as f64 + b.deathfade as f64 * if 0.00001 > step { 0.00001 } else { step }) as f32;
        cl.deathfade = bound(0.0, cl.deathfade, 0.9);
    } else {
        cl.deathfade = 0.0;
    }
    let fade = cl.deathfade;
    if fade > 0.0 {
        let a = alpha + fade - alpha * fade;
        if a > 0.0 {
            for (c, d) in color.iter_mut().zip([0.3, 0.0, 0.0]) {
                *c = alpha * (1.0 - fade) / a * *c + fade / a * d;
            }
        }
        alpha = a;
    }
    *b.viewblend = [color[0], color[1], color[2], alpha];
}
