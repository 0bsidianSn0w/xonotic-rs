// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_input.c (CL_UpdateMoveVars) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! cl.movevars: the physics settings of the server, from its stats, or our own cvars if it doesn't send any.

use super::*;
use crate::netchan::channel::PROTOCOL_QUAKEWORLD;

/// STAT_MOVEFLAGS
const MOVEFLAGS: usize = 225;
/// STAT_MOVEVARS_TICRATE: also tells whether the server sends these
const TICRATE: usize = 240;
/// MOVEFLAG_VALID
const VALID: u32 = 0x80000000;
/// MOVEFLAG_Q2AIRACCELERATE
const Q2AIRACCELERATE: u32 = 1;

/// CL_UpdateMoveVars
///
/// # Safety
/// `env` holds the addresses of the engine's globals.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_update_move_vars(env: *const Env) {
    let env = &*env;
    let cl = &mut *env.client;
    if env.protocol() == PROTOCOL_QUAKEWORLD {
        cl.moveflags = 0; // cl_parse.c has set the rest
    } else if cl.stats[TICRATE] != 0 {
        from_stats(cl);
    } else {
        from_cvars(cl, env);
    }

    // old servers of Nexuiz
    if cl.moveflags & VALID == 0 && env.gamemode() == gamemode_t::GAME_NEXUIZ {
        cl.moveflags = Q2AIRACCELERATE;
    }
    if cl.movevars_aircontrol_power <= 0.0 {
        cl.movevars_aircontrol_power = 2.0;
    }
}

fn from_stats(cl: &mut client_state_t) {
    // cl.statsf is the same memory
    let stats = cl.stats;
    let stat = |i: usize| f32::from_bits(stats[i] as u32);
    cl.moveflags = stats[MOVEFLAGS] as u32;
    cl.movevars_ticrate = stat(TICRATE);
    cl.movevars_airaccel_qw_stretchfactor = stat(220);
    cl.movevars_aircontrol_penalty = stat(221);
    cl.movevars_airspeedlimit_nonqw = stat(222);
    cl.movevars_airstrafeaccel_qw = stat(223);
    cl.movevars_aircontrol_power = stat(224);
    cl.movevars_warsowbunny_airforwardaccel = stat(226);
    cl.movevars_warsowbunny_accel = stat(227);
    cl.movevars_warsowbunny_topspeed = stat(228);
    cl.movevars_warsowbunny_turnaccel = stat(229);
    cl.movevars_warsowbunny_backtosideratio = stat(230);
    cl.movevars_airstopaccelerate = stat(231);
    cl.movevars_airstrafeaccelerate = stat(232);
    cl.movevars_maxairstrafespeed = stat(233);
    cl.movevars_aircontrol = stat(234);
    cl.movevars_wallfriction = stat(237);
    cl.movevars_friction = stat(238);
    cl.movevars_waterfriction = stat(239);
    cl.movevars_timescale = stat(241);
    cl.movevars_gravity = stat(242);
    cl.movevars_stopspeed = stat(243);
    cl.movevars_maxspeed = stat(244);
    cl.movevars_spectatormaxspeed = stat(245);
    cl.movevars_accelerate = stat(246);
    cl.movevars_airaccelerate = stat(247);
    cl.movevars_wateraccelerate = stat(248);
    cl.movevars_entgravity = stat(249);
    cl.movevars_jumpvelocity = stat(250);
    cl.movevars_edgefriction = stat(251);
    cl.movevars_maxairspeed = stat(252);
    cl.movevars_stepheight = stat(253);
    cl.movevars_airaccel_qw = stat(254);
    cl.movevars_airaccel_sideways_friction = stat(255);
}

fn from_cvars(cl: &mut client_state_t, env: &Env) {
    // negative: the general setting instead
    let or = |special: f32, general: f32| if special < 0.0 { general } else { special };
    let accelerate = env.cl_movement_accelerate().value;
    let friction = env.cl_movement_friction().value;
    let timescale = env.host_timescale().value;
    cl.moveflags = 0;
    cl.movevars_ticrate = 0.0; // not known, which the packet timing checks for
    cl.movevars_timescale = if env.demoplayback() || timescale <= 0.0 { 1.0 } else { timescale };
    cl.movevars_gravity = env.sv_gravity().value;
    cl.movevars_stopspeed = env.cl_movement_stopspeed().value;
    cl.movevars_maxspeed = env.cl_movement_maxspeed().value;
    cl.movevars_spectatormaxspeed = env.cl_movement_maxspeed().value;
    cl.movevars_accelerate = accelerate;
    cl.movevars_airaccelerate = or(env.cl_movement_airaccelerate().value, accelerate);
    cl.movevars_wateraccelerate = or(env.cl_movement_wateraccelerate().value, accelerate);
    cl.movevars_friction = friction;
    cl.movevars_wallfriction = env.cl_movement_wallfriction().value;
    cl.movevars_waterfriction = or(env.cl_movement_waterfriction().value, friction);
    cl.movevars_entgravity = 1.0;
    cl.movevars_jumpvelocity = env.cl_movement_jumpvelocity().value;
    cl.movevars_edgefriction = env.cl_movement_edgefriction().value;
    cl.movevars_maxairspeed = env.cl_movement_maxairspeed().value;
    cl.movevars_stepheight = env.cl_movement_stepheight().value;
    cl.movevars_airaccel_qw = env.cl_movement_airaccel_qw().value;
    cl.movevars_airaccel_qw_stretchfactor = 0.0;
    cl.movevars_airaccel_sideways_friction = env.cl_movement_airaccel_sideways_friction().value;
    cl.movevars_airstopaccelerate = 0.0;
    cl.movevars_airstrafeaccelerate = 0.0;
    cl.movevars_maxairstrafespeed = 0.0;
    cl.movevars_airstrafeaccel_qw = 0.0;
    cl.movevars_aircontrol = 0.0;
    cl.movevars_aircontrol_power = 2.0;
    cl.movevars_aircontrol_penalty = 0.0;
    cl.movevars_warsowbunny_airforwardaccel = 0.0;
    cl.movevars_warsowbunny_accel = 0.0;
    cl.movevars_warsowbunny_topspeed = 0.0;
    cl.movevars_warsowbunny_turnaccel = 0.0;
    cl.movevars_warsowbunny_backtosideratio = 0.0;
    cl.movevars_airspeedlimit_nonqw = 0.0;
}
