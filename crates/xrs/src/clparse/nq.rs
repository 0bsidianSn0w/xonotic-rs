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

//! The commands of NetQuake style messages, Xonotic's included.

use super::dispatch::*;
use super::engine::*;
use super::env::*;
use super::{clientdata, download, nettime, print, serverinfo, spawn, tempent};
use crate::sys::gamemode_t::GAME_TENEBRAE;
use core::ffi::{c_char, c_int};
use core::ptr::null;

/// the first entity update is the final signon stage
unsafe fn first_update(e: &Env) {
    if *e.signon == SIGNONS - 1 {
        xrs_clcb_signon_reply(SIGNONS);
    }
}

/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn message(e: &Env) {
    let mut log = Log::new(&SVC);
    loop {
        if (*e.message).badread {
            Host_Error(c"CL_ParseServerMessage: Bad server message".as_ptr());
        }
        let command = e.byte();
        if command == -1 {
            return log.show_end(e);
        }
        log.add(command);
        log.show(e, command);
        // the high bit: a fast update of an entity
        if command & 128 != 0 {
            first_update(e);
            EntityFrameQuake_ReadEntity(command & 127);
            continue;
        }
        if !execute(e, command) {
            log.illegible();
        }
    }
}

/// False: there is no such command.
#[inline]
unsafe fn execute(e: &Env, command: c_int) -> bool {
    let cl = e.cl;
    let bjp23 = || matches!(e.protocol(), BJP2 | BJP3);
    match command {
        // svc_nop
        1 => {
            if *e.signon < SIGNONS {
                Con_Print(c"<-- server to client keepalive\n".as_ptr());
            }
        }
        // svc_disconnect
        2 => disconnect(e, || {
            if e.protocol() != DP8 {
                return c"Server disconnected".as_ptr();
            }
            e.string();
            e.text
        }),
        // svc_updatestat
        3 => {
            let i = stat(e, c"svc_updatestat: %i is invalid");
            (*cl).stats[i] = e.long();
        }
        // svc_version
        4 => serverinfo::protocol(e, c"CL_ParseServerMessage"),
        // svc_setview
        5 => setview(e),
        6 => spawn::start_sound(e, bjp23()),
        // svc_time
        7 => {
            let time = e.float();
            nettime::received(e, time as f64);
        }
        // svc_print
        8 => {
            let text = e.string();
            if print::examine(e, text) {
                CSQC_AddPrintText(e.text, text.len());
            }
        }
        // svc_stufftext
        9 => {
            let text = e.string();
            // Skip ProQuake's messages (updates of the team scores in the status bar): 1, and then more control
            // characters. Only for protocols that ProQuake has.
            let skip = match e.protocol() {
                QUAKE | QUAKEDP if text.first() == Some(&1) => text.iter().take_while(|c| (1..=0x1f).contains(*c)).count(),
                _ => 0,
            };
            CL_VM_Parse_StuffCmd(e.text.add(skip), text.len() - skip);
        }
        10 => setangle(e),
        11 => xrs_clcb_serverinfo(),
        12 => lightstyle(e),
        // svc_updatename
        13 => {
            let score = e.client(c"svc_updatename");
            let name = e.string();
            strlcpy(&raw mut (*score).name as *mut c_char, (*score).name.len(), name, c"CL_ParseServerMessage");
        }
        14 => {
            let score = e.client(c"svc_updatefrags");
            (*score).frags = e.short();
        }
        15 => clientdata::parse(e),
        16 => stopsound(e),
        17 => {
            let score = e.client(c"svc_updatecolors");
            (*score).colors = e.byte();
        }
        18 => CL_ParseParticleEffect(),
        19 => V_ParseDamage(),
        20 => spawn::static_entity(e, false),
        22 => spawn::spawn_baseline(e, false, c"svc_spawnbaseline"),
        23 => {
            if !CL_VM_Parse_TempEntity() {
                tempent::quake(e);
            }
        }
        24 => setpause(e),
        // svc_signonnum
        25 => {
            let stage = e.byte();
            // It's rude to kick off a client that missed the reconnect somehow, so 1 is allowed even at 1.
            if stage <= *e.signon && stage != 1 {
                Host_Error(c"Received signon %i when at %i".as_ptr(), stage, *e.signon);
            }
            xrs_clcb_signon_reply(stage);
        }
        // svc_centerprint
        26 => {
            let text = e.string();
            CL_VM_Parse_CenterPrint(e.text, text.len());
        }
        27 => (*cl).stats[clientdata::MONSTERS] = (*cl).stats[clientdata::MONSTERS].wrapping_add(1),
        28 => (*cl).stats[clientdata::SECRETS] = (*cl).stats[clientdata::SECRETS].wrapping_add(1),
        29 => spawn::static_sound(e, bjp23()),
        // svc_intermission, svc_finale, svc_cutscene
        30 | 31 | 34 => {
            let kind = match command {
                30 => 1,
                31 => 2,
                _ => 3,
            };
            intermission(e, kind);
            CL_VM_UpdateIntermissionState(kind);
            if kind != 1 {
                e.string();
                SCR_CenterPrint(e.text);
            }
        }
        // svc_cdtrack
        32 => {
            (*cl).cdtrack = e.byte();
            (*cl).looptrack = e.byte();
            cdtrack(e);
        }
        33 => xrs_clcb_sellscreen(),
        // svc_showlmp, svc_hidelmp
        35 | 36 => {
            if *e.gamemode == GAME_TENEBRAE as c_int {
                tenebrae(e, command == 36);
            } else if command == 36 {
                SHOWLMP_decodehide();
            } else {
                SHOWLMP_decodeshow();
            }
        }
        // svc_skybox
        37 => {
            e.string();
            R_SetSkyBox(e.text);
        }
        50 => download::data(e),
        // svc_updatestatubyte
        51 => {
            let i = stat(e, c"svc_updatestat: %i is invalid");
            (*cl).stats[i] = e.byte();
        }
        52 => spawn::effect(e, false),
        53 => spawn::effect(e, true),
        // svc_sound2 in the first protocols, svc_precache from DP6 on
        54 => {
            if matches!(e.protocol(), DP3..=DP1) {
                spawn::start_sound(e, true);
            } else {
                precache(e);
            }
        }
        55 => spawn::spawn_baseline(e, true, c"svc_spawnbaseline2"),
        56 => spawn::static_entity(e, true),
        // svc_entities
        57 => {
            first_update(e);
            match e.protocol() {
                DP3..=DP1 => EntityFrame_CL_ReadFrame(),
                DP4 => EntityFrame4_CL_ReadFrame(),
                _ => EntityFrame5_CL_ReadFrame(),
            }
        }
        58 => CSQC_ReadEntities(),
        59 => spawn::static_sound(e, true),
        60 => spawn::trail_particles(e),
        61 => spawn::point_particles(e, false),
        62 => spawn::point_particles(e, true),
        _ => return false,
    }
    true
}

/// svc_setview
unsafe fn setview(e: &Env) {
    let cl = e.cl;
    let view = e.ushort();
    (*cl).viewentity = view;
    if view >= MAX_EDICTS {
        Host_Error(c"svc_setview >= MAX_EDICTS".as_ptr());
    }
    spawn::room_for(e, view);
    // the first one is taken for the real player entity
    if (*cl).realplayerentity == 0 {
        (*cl).realplayerentity = view;
    }
    if (1..=(*cl).maxclients).contains(&view) {
        (*cl).playerentity = view;
    }
}

/// svc_precache: a model or sound that wasn't in the lists of svc_serverinfo
unsafe fn precache(e: &Env) {
    let cl = e.cl;
    let i = e.ushort();
    let name = e.string();
    let outside = |i: c_int, max: c_int| Con_Printf(c"svc_precache: index %i outside range %i...%i\n".as_ptr(), i, 1 as c_int, max);
    if i < 32768 {
        if !(1..MAX_MODELS).contains(&i) {
            return outside(i, MAX_MODELS);
        }
        // a submodel belongs to the map
        let parent = if name.first() == Some(&b'*') { &raw const (*cl).model_name[1] as *const c_char } else { null() };
        let model = Mod_ForName(e.text, false, false, parent);
        if model.is_null() {
            Con_DPrintf(c"svc_precache: Mod_ForName(\"%s\") failed\n".as_ptr(), e.text);
        }
        (*cl).model_precache[i as usize] = model;
    } else {
        let i = i - 32768;
        if !(1..MAX_SOUNDS).contains(&i) {
            return outside(i, MAX_SOUNDS);
        }
        let sfx = S_PrecacheSound(e.text, true, true);
        if sfx.is_null() && (*e.snd_initialized).integer != 0 {
            Con_DPrintf(c"svc_precache: S_PrecacheSound(\"%s\") failed\n".as_ptr(), e.text);
        }
        (*cl).sound_precache[i as usize] = sfx;
    }
}

/// Tenebrae has particle effects under these numbers: they are skipped.
unsafe fn tenebrae(e: &Env, repeating: bool) {
    for _ in 0..if repeating { 6 } else { 3 } {
        e.coord();
    }
    e.byte();
    if repeating {
        e.long();
        e.long();
    }
    e.string();
}
