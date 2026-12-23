// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_parse.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! CL_NetworkTimeReceived: the server's clock, and how cl.time follows it.

use super::engine::*;
use super::env::*;
use crate::sys::client_state_t;

/// The settings of cl_nettimesync* for one update
pub struct Sync {
    /// cl_nettimesyncboundmode, 0 to 7
    pub mode: i32,
    pub factor: f32,
    pub tolerance: f32,
}

/// Moves cl.time towards the last two server times (cl.mtime, 0 is the newer one)
pub fn follow(cl: &mut client_state_t, sync: &Sync) {
    let [new, old] = cl.mtime;
    let timescale = cl.movevars_timescale as f64;
    // the Quake3 method: up to 2ms into the past or 1ms forward
    let creep = |time: f64| bound(time - 0.002 * timescale, old, time + 0.001 * timescale);
    match sync.mode {
        // no bounding, only the optional gradual correction
        0 => cl.time += (old - cl.time) * bound(0.0, sync.factor, 1.0) as f64,
        1..=3 => {
            cl.time += (old - cl.time) * bound(0.0, sync.factor, 1.0) as f64;
            let high = old + (new - old) * sync.tolerance as f64;
            let outside = |t: f64| (t < old, t > high);
            let (now, before) = (outside(cl.time), outside(cl.oldtime));
            match sync.mode {
                1 => cl.time = bound(old, cl.time, new),
                2 if now.0 || now.1 => cl.time = old,
                3 if now.0 && before.0 || now.1 && before.1 => cl.time = old,
                _ => {}
            }
        }
        4 | 5 => {
            let off = (cl.time - old).abs();
            if off > 0.5 {
                cl.time = old;
            } else if off > 0.1 {
                cl.time += 0.5 * (old - cl.time);
            } else if sync.mode == 5 {
                cl.time = creep(cl.time);
            } else if cl.time > old {
                cl.time -= 0.002 * timescale;
            } else {
                cl.time += 0.001 * timescale;
            }
        }
        6 => cl.time = creep(bound(old, cl.time, new)),
        _ => {
            // The rolling harmonic mean of the errors gives large outliers little weight; the correction is at most
            // 10% of it. After packet loss cl.mtime[1] can be very old, so it is avoided if possible.
            let target = if cl.movevars_ticrate != 0.0 { new - cl.movevars_ticrate as f64 } else { old };
            let off = (cl.time - target).abs();
            let off = if off > f32::MIN_POSITIVE as f64 { off } else { f32::MIN_POSITIVE as f64 };
            let n = cl.ts_error_stor.len();
            cl.ts_error_stor[cl.ts_error_num as usize % n] = (1.0 / off) as f32;
            cl.ts_error_num = ((cl.ts_error_num as usize + 1) % n) as u8;
            let sum = cl.ts_error_stor.iter().fold(0.0f32, |a, b| a + b);
            let error = (0.1f32 / (sum / n as f32)) as f64;
            cl.time = bound(cl.time - error, target, cl.time + error);
        }
    }
}

/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn received(e: &Env, newtime: f64) {
    let cl = e.cl;
    (*cl).opt_inputs_since_update = 0;
    (*cl).mtime = [newtime, (*cl).mtime[0]];
    let [new, old] = (*cl).mtime;
    if *e.timedemo || old == new || *e.signon < SIGNONS {
        (*cl).mtime[1] = newtime;
        (*cl).time = newtime;
    } else if *e.demoplayback {
        // Time that falls behind in a demo means that mtime[1] was altered because of a large gap, so it is taken for an
        // instant change (this can also happen with heavy packet loss in the demo).
        if (*cl).time < newtime - 0.1 {
            (*cl).time = newtime;
            (*cl).mtime[1] = newtime;
        }
    } else if e.protocol() != QUAKEWORLD {
        let old = if old > new - 0.1 { old } else { new - 0.1 };
        (*cl).mtime[1] = old;
        if (*e.developer_extra).integer != 0 && *e.vid_activewindow {
            let time = (*cl).time;
            if time < old - (new - old) {
                Con_DPrintf(c"--- cl.time < cl.mtime[1] (%f < %f ... %f)\n".as_ptr(), time, old, new);
            } else if time > new + (new - old) {
                Con_DPrintf(c"--- cl.time > cl.mtime[0] (%f > %f ... %f)\n".as_ptr(), time, old, new);
            }
        }
        let mode = e.cl_nettimesyncboundmode;
        while !(0..=7).contains(&(*mode).integer) {
            Cvar_SetQuick(mode, (*mode).defstring);
        }
        let sync = Sync { mode: (*mode).integer, factor: (*e.cl_nettimesyncfactor).value, tolerance: (*e.cl_nettimesyncboundtolerance).value };
        follow(&mut *cl, &sync);
    }
    // this packet probably contains an update of the player, which the prediction starts from
    (*cl).movement_replay = true;
    // svc_clientdata may set this later in the message
    (*cl).onground = false;
    // [0]: cl.viewangles are interpolated from cl.mviewangles this frame, which makes spectating smoother
    (*cl).fixangle = [false, (*cl).fixangle[0]];
    if !*e.demoplayback {
        (*cl).mviewangles[1] = (*cl).mviewangles[0];
    }
    // the QuakeC's server times, critical for proper sync
    CSQC_UpdateNetworkTimes((*cl).mtime[0], (*cl).mtime[1]);
    // (only with ODE)
    xrs_clcb_world_physics();
    // with lerp excess, only entities that also get an update in this message are interpolated
    if (*e.cl_lerpexcess).value > 0.0 {
        for i in 1..(*cl).num_entities.max(1) as usize {
            if *(*cl).entities_active.add(i) != 0 {
                (*(*cl).entities.add(i)).persistent.lerpdeltatime = 0.0;
            }
        }
    }
}
