// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/view.c (V_CalcRefdefUsing) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The view from the player's eyes: how it and the gun bob, lean and follow.
//!
//! The order matters, as each part adds to floats: following and leaning, bobbing up and down, sideways, after a
//! fall, then kicks and roll of the view alone, then the bobbing of the gun alone.

use super::view::{on, trace, Player, View, ViewCvars};
use super::*;
use crate::clents::angles::{forward_up, right};
use crate::clents::{boundd, boundf};
use crate::msg::write::c_int_f64;
use core::f64::consts::PI;

/// a filter's state moves to `value` by the part `frac`
fn lowpass(value: f32, frac: f32, store: &mut f32) -> f32 {
    let frac = boundf(0.0, frac, 1.0);
    *store = *store * (1.0 - frac) + value * frac;
    *store
}

fn highpass(value: f32, frac: f32, store: &mut f32) -> f32 {
    value - lowpass(value, frac, store)
}

/// the same, but the state is never further than `limit` from `value`
fn highpass_limited(value: f32, frac: f32, limit: f32, store: &mut f32) -> f32 {
    lowpass(value, frac, store);
    *store = boundf(value - limit, *store, value + limit);
    value - *store
}

fn dot(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// a float plus a double, as float
fn add(a: f32, b: f64) -> f32 {
    (a as f64 + b) as f32
}

/// The view (`origin`, `angles`) and the origin and angles of the gun, for a living player in first person.
///
/// # Safety
/// `v` is filled in from the client.
pub(super) unsafe fn from_eyes(v: &View, player: &Player, origin: &mut [f32; 3], angles: &mut [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let (cl, c) = (v.cl, &*v.cvars);
    let time = (*cl).time;
    let frametime = ((time - (*cl).calcrefdef_prevtime) * (*cl).movevars_timescale as f64) as f32;
    let classic = on(c.bobmodel_classic());

    let (mut gunorigin, gunangles) = if on(c.followmodel()) || on(c.leanmodel()) { follow(&mut *cl, c, player.teleported, frametime, origin, angles) } else { (*origin, *angles) };

    let speed = boundd(0.0, ((player.velocity[0] * player.velocity[0] + player.velocity[1] * player.velocity[1]) as f64).sqrt(), c.bob_velocity_limit() as f64);
    // (of the last kind of bobbing that is turned on: the classic gun uses it)
    let mut bob = 0.0;
    if c.bob() != 0.0 && c.bobcycle() != 0.0 {
        bob = bob_up(c, time, speed, classic, origin);
        origin[2] = add(origin[2], bob);
        if !classic {
            gunorigin[2] = add(gunorigin[2], bob);
        }
    }
    if c.bob2() != 0.0 && c.bob2cycle() != 0.0 {
        let side;
        (bob, side) = bob_sideways(&mut *cl, c, player, angles);
        for i in 0..2 {
            origin[i] += side[i];
            gunorigin[i] += side[i];
        }
    }
    if c.bobfall() != 0.0 && c.bobfallcycle() != 0.0 {
        if let Some(fall) = bob_fall(&mut *cl, c, player, frametime) {
            origin[2] = add(origin[2], fall);
            gunorigin[2] = add(gunorigin[2], fall);
        }
    }
    *angles = v.kick(player);
    if c.bobmodel() != 0.0 {
        if classic {
            let forward = forward_up(&gunangles).0;
            for (o, f) in gunorigin.iter_mut().zip(forward) {
                *o = add(*o, f as f64 * bob * 0.4);
            }
            gunorigin[2] = add(gunorigin[2], bob);
            if c.viewmodel_quake() != 0.0 {
                // higher with a smaller view, as in Quake
                gunorigin[2] += match c.viewsize() {
                    110.0 | 90.0 => 1.0,
                    100.0 => 2.0,
                    80.0 => 0.5,
                    _ => 0.0,
                };
            }
        } else {
            swing(&*cl, c, player.onground, speed, &gunangles, &mut gunorigin);
        }
    }
    (gunorigin, gunangles)
}

/// cl_followmodel, cl_leanmodel: the gun lags behind when the view moves and turns
unsafe fn follow(cl: &mut client_state_t, c: &ViewCvars, teleported: bool, frametime: f32, origin: &[f32; 3], angles: &[f32; 3]) -> ([f32; 3], [f32; 3]) {
    // nothing to lag behind; the filters recover by themselves. (The result isn't perfect)
    if teleported {
        cl.gunangles_prev = *angles;
        cl.gunorg_prev = *origin;
    }
    // sideways twice, then up
    let each = |side: f32, up: f32| [side, side, up];

    // the quick part of the movement, about its speed. The states are kept relative to the last view
    let frac = each(frametime * c.follow_side_highpass1(), frametime * c.follow_up_highpass1());
    let limit = each(c.follow_side_limit(), c.follow_up_limit());
    let speed = each(c.follow_side_speed(), c.follow_up_speed());
    let mut gunorigin = [0.0; 3];
    for i in 0..3 {
        let state = &mut cl.gunorg_highpass[i];
        *state += cl.gunorg_prev[i];
        gunorigin[i] = highpass_limited(origin[i], frac[i], limit[i], state) * -speed[i];
        *state -= origin[i];
    }
    cl.gunorg_prev = *origin;

    // pitch, yaw, roll
    let frac = [frametime * c.lean_up_highpass1(), frametime * c.lean_side_highpass1(), 0.0];
    let limit = [c.lean_up_limit(), c.lean_side_limit(), 0.0];
    let speed = [c.lean_up_speed(), c.lean_side_speed(), 0.0];
    let mut gunangles = [0.0; 3];
    for i in 0..3 {
        let state = &mut cl.gunangles_highpass[i];
        *state += cl.gunangles_prev[i];
        // the short way round
        *state = add(*state, 360.0 * (((angles[i] - *state) / 360.0) as f64 + 0.5).floor());
        gunangles[i] = highpass_limited(angles[i], frac[i], limit[i], state) * -speed[i];
        *state -= angles[i];
    }
    gunangles[2] = 0.0;
    cl.gunangles_prev = *angles;

    // from speed to acceleration, and that smoothed: the state of the last filter is the result
    let high = each(frametime * c.follow_side_highpass(), frametime * c.follow_up_highpass());
    let low = each(frametime * c.follow_side_lowpass(), frametime * c.follow_up_lowpass());
    for i in 0..3 {
        let x = highpass(gunorigin[i], high[i], &mut cl.gunorg_adjustment_highpass[i]);
        gunorigin[i] = origin[i] + lowpass(x, low[i], &mut cl.gunorg_adjustment_lowpass[i]);
    }
    let high = [frametime * c.lean_up_highpass(), frametime * c.lean_side_highpass(), 0.0];
    let low = [frametime * c.lean_up_lowpass(), frametime * c.lean_side_lowpass(), 0.0];
    for i in 0..3 {
        let x = highpass(gunangles[i], high[i], &mut cl.gunangles_adjustment_highpass[i]);
        gunangles[i] = angles[i] + lowpass(x, low[i], &mut cl.gunangles_adjustment_lowpass[i]);
    }
    (gunorigin, gunangles)
}

/// The part of the way through a cycle of so many seconds, from 0 to 1.
fn part_of(time: f64, cycle: f32) -> f64 {
    let c = time / cycle as f64;
    c - c_int_f64(c) as f64
}

/// cl_bob: up and down
unsafe fn bob_up(c: &ViewCvars, time: f64, speed: f64, classic: bool, origin: &[f32; 3]) -> f64 {
    let mut limit = if classic { 4.0 } else { c.bob_limit() };
    if on(c.bob_limit_heightcheck()) {
        // less if there isn't the room; a bit more than the bobbing needs, for the near clip plane
        let liquids = on(c.bob_limit_heightcheck_liquids());
        let room = |height: f32| trace(origin, &[origin[0], origin[1], origin[2] + c.bob_limit() * height], liquids).fraction as f32;
        let (up, down) = (room(1.1), room(-0.5));
        limit *= if up < down { up } else { down };
    }
    let up = c.bobup();
    let cycle = part_of(time, c.bobcycle());
    // cl_bobup is the time the upper half of the sine takes
    let cycle = if cycle < up as f64 { PI * cycle / up as f64 } else { PI + PI * (cycle - up as f64) / (1.0 - up as f64) };
    let bob = speed * c.bob() as f64;
    let bob = bob * 0.3 + bob * 0.7 * cycle.sin();
    boundd(-7.0, bob, limit as f64)
}

/// cl_bob2: to the sides when walking forward, and the other way round. The result is the cosine and the movement.
unsafe fn bob_sideways(cl: &mut client_state_t, c: &ViewCvars, player: &Player, angles: &[f32; 3]) -> (f64, [f32; 3]) {
    let cycle = part_of(cl.time, c.bob2cycle());
    let cycle = if cycle < 0.5 { (PI * cycle / 0.5).cos() } else { (PI + PI * (cycle - 0.5) / 0.5).cos() };
    let bob = c.bob2() as f64 * cycle;
    // goes back to normal after leaving the ground (or with jump held, for bunny hopping)
    if player.onground && !player.jump {
        cl.bob2_smooth = 1.0;
    } else if cl.bob2_smooth > 0.0 {
        cl.bob2_smooth -= boundf(0.0, c.bob2smooth(), 1.0);
    } else {
        cl.bob2_smooth = 0.0;
    }
    let (forward, up) = forward_up(angles);
    let right = right(angles);
    let limit = c.bob_velocity_limit();
    let side = boundf(-limit, dot(&player.velocity, &right) * cl.bob2_smooth, limit);
    let front = boundf(-limit, dot(&player.velocity, &forward) * cl.bob2_smooth, limit);
    let scale = |v: f32| (v as f64 * bob) as f32;
    (bob, core::array::from_fn(|i| side * scale(forward[i]) + front * scale(right[i]) + 0.0 * up[i]))
}

/// cl_bobfall: down and up again after a fall
unsafe fn bob_fall(cl: &mut client_state_t, c: &ViewCvars, player: &Player, frametime: f32) -> Option<f64> {
    if !player.onground {
        let z = player.velocity[2];
        cl.bobfall_speed = (boundf(-400.0, z, 0.0) as f64 * boundd(0.0, c.bobfall() as f64, 0.1)) as f32;
        cl.bobfall_swing = if z < -c.bobfallminspeed() { 1.0 } else { 0.0 };
        return None;
    }
    let swing = cl.bobfall_swing - c.bobfallcycle() * frametime;
    cl.bobfall_swing = if 0.0 > swing { 0.0 } else { swing };
    Some((PI * cl.bobfall_swing as f64).sin() * cl.bobfall_speed as f64)
}

/// cl_bobmodel without cl_bobmodel_classic: the gun swings while running
unsafe fn swing(cl: &client_state_t, c: &ViewCvars, onground: bool, speed: f64, gunangles: &[f32; 3], gunorigin: &mut [f32; 3]) {
    let up = forward_up(gunangles).1;
    let right = right(gunangles);
    let s = (cl.time * c.bobmodel_speed() as f64) as f32;
    // starts and stops within 0.2 seconds
    let t = if onground {
        let since = cl.time - cl.hitgroundtime;
        if since < 0.2 {
            boundd(0.0, since as f32 as f64, 0.2) as f32 * 5.0
        } else {
            1.0
        }
    } else {
        (0.2 - boundd(0.0, (cl.time - cl.lastongroundtime) as f32 as f64, 0.2)) as f32 * 5.0
    };
    let speed = (speed * 0.01f32 as f64) as f32;
    let scale = c.viewmodel_scale();
    let bob = (speed * c.bobmodel_side() * scale) as f64 * (s as f64).sin() * t as f64;
    *gunorigin = core::array::from_fn(|i| add(gunorigin[i], bob * right[i] as f64));
    let bob = (speed * c.bobmodel_up() * scale) as f64 * ((s * 2.0) as f64).cos() * t as f64;
    *gunorigin = core::array::from_fn(|i| add(gunorigin[i], bob * up[i] as f64));
}
