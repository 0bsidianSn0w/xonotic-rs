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

//! svc_serverinfo: which protocol, how many players, the level's name, and the lists of models and sounds. cl_parse.c
//! wipes the old level's state before this, and loads what is named here after it.

use super::engine::*;
use super::env::*;
use super::qwlists::{read_names, TOO_MANY_MODELS, TOO_MANY_SOUNDS};
use crate::sys::gamemode_t::GAME_NEHAHRA;
use crate::sys::scoreboard_t;
use core::ffi::{c_char, c_int, c_uint};

/// MAX_SCOREBOARD
const MAX_SCOREBOARD: c_int = 255;
/// players on a QuakeWorld server
const QW_CLIENTS: c_int = 32;
const GAME_COOP: c_int = 0;
const GAME_DEATHMATCH: c_int = 1;

/// A protocol number the server sends. `from` is the function for the error message.
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn protocol(e: &Env, from: &core::ffi::CStr) {
    let number = e.long();
    let mut protocol: c_uint = Protocol_EnumForNumber(number);
    if protocol == 0 {
        Host_Error(c"%s: Server is unrecognized protocol number (%i)".as_ptr(), from.as_ptr(), number);
    }
    // hack for unmarked Nehahra movie demos which had a custom protocol
    if protocol == QUAKEDP && *e.demoplayback && *e.gamemode == GAME_NEHAHRA as c_int {
        protocol = NEHAHRAMOVIE;
    }
    *e.protocol = protocol;
}

unsafe fn new_scores(e: &Env, maxclients: c_int) {
    (*e.cl).maxclients = maxclients;
    (*e.cl).scores = xrs_clcb_alloc(true, maxclients as usize * size_of::<scoreboard_t>()) as *mut scoreboard_t;
}

/// the level's name; it is still in e.text afterwards
unsafe fn worldmessage(e: &Env) {
    let title = e.string();
    strlcpy(&raw mut (*e.cl).worldmessage as *mut c_char, MAX_QPATH, title, c"CL_ParseServerInfo");
}

/// The parsing in CL_ParseServerInfo. `nummodels` and `numsounds` get one more than the length of the lists (QuakeWorld
/// sends those later).
///
/// # Safety
/// `e` is the C's table (see `Env`), `nummodels` and `numsounds` are valid. CL_ClearState was called.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_parse_serverinfo(e: *const Env, nummodels: *mut c_int, numsounds: *mut c_int) {
    let e = &*e;
    let cl = e.cl;
    protocol(e, c"CL_ParseServerInfo");
    Con_Printf(c"Server protocol is %s\n".as_ptr(), Protocol_NameForEnum(e.protocol()));
    (*cl).num_entities = 1;
    if e.protocol() == QUAKEWORLD {
        return quakeworld(e);
    }

    let maxclients = e.byte();
    (*cl).maxclients = maxclients;
    if !(1..=MAX_SCOREBOARD).contains(&maxclients) {
        Host_Error(c"Bad maxclients (%u) from server".as_ptr(), maxclients);
    }
    new_scores(e, maxclients);
    (*cl).gametype = e.byte();
    // id's singleplayer demos contain GAME_DEATHMATCH
    if maxclients == 1 && e.protocol() == QUAKE {
        (*cl).gametype = GAME_COOP;
    }
    worldmessage(e);
    // no messages when playing the Nehahra movie
    if e.protocol() != NEHAHRAMOVIE {
        Con_Printf(c"\n<===================================>\n\n\x02%s\n".as_ptr(), e.text);
    }
    *nummodels = read_names(e, &raw mut (*cl).model_name as *mut _, 1, MAX_MODELS, TOO_MANY_MODELS);
    *numsounds = read_names(e, &raw mut (*cl).sound_name as *mut _, 1, MAX_SOUNDS, TOO_MANY_SOUNDS);
}

unsafe fn quakeworld(e: &Env) {
    let cl = e.cl;
    (*cl).qw_servercount = e.long();
    e.string();
    Con_Printf(c"server gamedir is %s\n".as_ptr(), e.text);
    let mut gamedir = e.text as *const c_char;
    if !FS_ChangeGameDirs(1, &mut gamedir, false) {
        Host_Error(c"CL_ParseServerInfo: unable to switch to server specified gamedir".as_ptr());
    }
    (*cl).gametype = GAME_DEATHMATCH;
    (*cl).maxclients = QW_CLIENTS;
    // (the high bit says that this player only watches; his scoreboard entry has that too)
    let player = e.byte() & 127;
    // the C took any, and the scoreboard and the prediction then read behind cl.scores
    if player >= QW_CLIENTS {
        Host_Error(c"CL_ParseServerInfo: bad player number %i".as_ptr(), player);
    }
    (*cl).viewentity = player + 1;
    (*cl).playerentity = player + 1;
    (*cl).realplayerentity = player + 1;
    new_scores(e, QW_CLIENTS);
    worldmessage(e);

    (*cl).movevars_gravity = e.float();
    (*cl).movevars_stopspeed = e.float();
    (*cl).movevars_maxspeed = e.float();
    (*cl).movevars_spectatormaxspeed = e.float();
    (*cl).movevars_accelerate = e.float();
    (*cl).movevars_airaccelerate = e.float();
    (*cl).movevars_wateraccelerate = e.float();
    (*cl).movevars_friction = e.float();
    (*cl).movevars_waterfriction = e.float();
    (*cl).movevars_entgravity = e.float();
    // those that aren't in the protocol
    (*cl).movevars_wallfriction = 0.0;
    (*cl).movevars_timescale = 1.0;
    (*cl).movevars_jumpvelocity = 270.0;
    (*cl).movevars_edgefriction = 1.0;
    (*cl).movevars_maxairspeed = 30.0;
    (*cl).movevars_stepheight = 18.0;
    (*cl).movevars_airaccel_qw = 1.0;
    (*cl).movevars_airaccel_sideways_friction = 0.0;

    Con_Printf(c"\n\n<===================================>\n\n\x02%s\n".as_ptr(), e.text);
}
