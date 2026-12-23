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

//! The commands of QuakeWorld messages.

use super::dispatch::*;
use super::engine::*;
use super::env::*;
use super::{clientdata, download, nettime, print, qwlists, spawn, tempent};
use core::ffi::{c_char, c_int};

/// the first entity update is the final signon stage
unsafe fn entities(e: &Env, delta: bool) {
    EntityFrameQW_CL_ReadFrame(delta);
    if *e.signon == SIGNONS - 1 {
        xrs_clcb_signon_reply(SIGNONS);
    }
}

/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn message(e: &Env) {
    let cl = e.cl;
    nettime::received(e, *e.realtime); // there is no clock in the protocol
    (*cl).qw_num_nails = 0;
    // fade weapon view kick
    let kick = (*cl).qw_weaponkick as f64 + 10.0 * bound(0.0, (*cl).time - (*cl).oldtime, 0.1);
    (*cl).qw_weaponkick = if kick < 0.0 { kick as f32 } else { 0.0 };
    // (a demo has no connection: the C read its sequence number from null there)
    if let Some(connection) = (*e.netcon).as_ref() {
        *e.servermovesequence = connection.qw.incoming_sequence;
    }

    let mut players_updated = false;
    let mut log = Log::new(&QW_SVC);
    loop {
        if (*e.message).badread {
            Host_Error(c"CL_ParseServerMessage: Bad QW server message".as_ptr());
        }
        let command = e.byte();
        if command == -1 {
            log.show_end(e);
            break;
        }
        log.add(command);
        if command >= 128 {
            Host_Error(c"CL_ParseServerMessage: invalid QW service command %i".as_ptr(), command);
        }
        log.show(e, command);
        if command == 42 {
            // qw_svc_playerinfo: all players are gone unless this message has them
            if !players_updated {
                players_updated = true;
                for i in 1..(*cl).maxclients.max(1) as usize {
                    *(*cl).entities_active.add(i) = 0;
                }
            }
            EntityStateQW_ReadPlayerUpdate();
        } else if !execute(e, command) {
            log.illegible();
        }
    }
    if players_updated {
        for i in 1..=(*cl).maxclients.max(0) as usize {
            if *(*cl).entities_active.add(i) == 0 {
                (*(*cl).entities.add(i)).state_current.active = 0;
            }
        }
    }
}

/// False: there is no such command.
#[inline]
unsafe fn execute(e: &Env, command: c_int) -> bool {
    let cl = e.cl;
    match command {
        // qw_svc_nop
        1 => {}
        2 => disconnect(e, || c"Server disconnected".as_ptr()),
        // qw_svc_updatestat
        3 => {
            let i = stat(e, c"svc_updatestat: %i is invalid");
            (*cl).stats[i] = e.byte();
        }
        6 => spawn::start_sound(e, false),
        8 => printed(e),
        // qw_svc_stufftext
        9 => {
            let text = e.string();
            CL_VM_Parse_StuffCmd(e.text, text.len());
        }
        10 => setangle(e),
        11 => xrs_clcb_serverinfo(),
        12 => lightstyle(e),
        14 => {
            let score = e.client(c"svc_updatefrags");
            (*score).frags = e.short();
        }
        16 => stopsound(e),
        19 => V_ParseDamage(),
        20 => spawn::static_entity(e, false),
        22 => spawn::spawn_baseline(e, false, c"svc_spawnbaseline"),
        23 => {
            if !CL_VM_Parse_TempEntity() {
                tempent::quakeworld(e);
            }
        }
        24 => setpause(e),
        // qw_svc_centerprint
        26 => {
            let text = e.string();
            CL_VM_Parse_CenterPrint(e.text, text.len());
        }
        27 => (*cl).stats[clientdata::MONSTERS] = (*cl).stats[clientdata::MONSTERS].wrapping_add(1),
        28 => (*cl).stats[clientdata::SECRETS] = (*cl).stats[clientdata::SECRETS].wrapping_add(1),
        29 => spawn::static_sound(e, false),
        // qw_svc_intermission
        30 => {
            intermission(e, 1);
            (*cl).qw_intermission_origin = e.vector();
            (*cl).qw_intermission_angles = [e.angle(), e.angle(), e.angle()];
        }
        // qw_svc_finale
        31 => {
            intermission(e, 2);
            e.string();
            SCR_CenterPrint(e.text);
        }
        // qw_svc_cdtrack
        32 => {
            (*cl).cdtrack = e.byte();
            (*cl).looptrack = (*cl).cdtrack;
            cdtrack(e);
        }
        33 => xrs_clcb_sellscreen(),
        // qw_svc_smallkick, qw_svc_bigkick
        34 => (*cl).qw_weaponkick = -2.0,
        35 => (*cl).qw_weaponkick = -4.0,
        36 => {
            let score = e.client(c"svc_updateping");
            (*score).qw_ping = e.short();
        }
        // qw_svc_updateentertime: seconds ago
        37 => {
            let score = e.client(c"svc_updateentertime");
            (*score).qw_entertime = ((*cl).time - e.float() as f64) as f32;
        }
        38 => {
            let i = stat(e, c"svc_updatestatlong: %i is invalid");
            (*cl).stats[i] = e.long();
        }
        // qw_svc_muzzleflash (in QuakeWorld this only works on clients)
        39 => {
            let i = e.ushort();
            if i >= MAX_EDICTS {
                Host_Error(c"CL_ParseServerMessage: svc_spawnbaseline: invalid entity number %i".as_ptr(), i);
            }
            spawn::room_for(e, i);
            (*(*cl).entities.add(i as usize)).persistent.muzzleflash = 1.0;
        }
        40 => qwlists::update_userinfo(e),
        41 => download::quakeworld(e),
        43 => clientdata::nails(e),
        // qw_svc_chokecount
        44 => {
            e.byte();
        }
        45 => qwlists::models(e),
        46 => qwlists::sounds(e),
        47 => entities(e, false),
        48 => entities(e, true),
        49 => (*cl).movevars_maxspeed = e.float(),
        // qw_svc_entgravity
        50 => {
            let gravity = e.float();
            (*cl).movevars_entgravity = if gravity == 0.0 { 1.0 } else { gravity };
        }
        51 => qwlists::setinfo(e),
        52 => qwlists::serverinfo(e),
        53 => {
            let score = e.client(c"svc_updatepl");
            (*score).qw_packetloss = e.byte();
        }
        _ => return false,
    }
    true
}

/// qw_svc_print
unsafe fn printed(e: &Env) {
    const CHAT: c_int = 3;
    let level = e.byte();
    let text = e.string();
    if !print::examine(e, text) {
        return;
    }
    if level != CHAT {
        return CSQC_AddPrintText(e.text, text.len());
    }
    // chat is marked with a 1 in front
    let mut line = core::mem::MaybeUninit::<[c_char; 1024]>::uninit();
    let line = line.as_mut_ptr() as *mut c_char;
    let len = dpsnprintf(line, 1024, c"\x01%s".as_ptr(), e.text);
    // (cut: the C passed on the -1 as the length, and the length of the QuakeC's text buffer went below 0)
    CSQC_AddPrintText(line, if len < 0 { 1023 } else { len as usize });
}
