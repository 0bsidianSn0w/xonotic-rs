// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_user.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The commands a client sends while it connects: prespawn, spawn and begin

use super::connect::check_rejoined;
use super::edict::{execute, execute_for, global, prog};
use super::engine::*;
use super::num::{int, Out};
use super::types::{MAX_CL_STATS, MAX_LIGHTSTYLES};
use super::*;

/// SV_PreSpawn_f: the client has read svc_serverinfo and loaded the map
///
/// # Safety
/// host_client is a client.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_prespawn() {
    let client = host();
    if (*client).prespawned {
        Con_Print(c"prespawn not valid -- already prespawned\n".as_ptr());
        return;
    }
    (*client).prespawned = true;
    if !(*client).netconnection.is_null() {
        let out = Out(&raw mut (*(*client).netconnection).message);
        out.bytes(sv.signon.data, sv.signon.cursize);
        out.byte(SVC_SIGNONNUM);
        out.byte(2);
        // reliable messages are possible again
        (*client).sendsignon = 0;
    }
    // it will send its name soon
    (*client).nametime = 0.0;
}

/// Runs the QuakeC for a player that enters the game
unsafe fn enter_game() {
    let client = host();
    let ent = (*client).edict.num();
    let functions = &raw const (*prog()).funcoffsets;
    if sv.loadgame {
        // the player's entity is there already
        if (*functions).RestoreGame != 0 {
            Con_DPrint(c"Calling RestoreGame\n".as_ptr());
            execute_for(ent, (*functions).RestoreGame, c"QC function RestoreGame is missing");
        }
        return;
    }
    *global::parm1() = (*client).spawn_parms;
    (*client).clientconnectcalled = true;
    execute_for(ent, (*functions).ClientConnect, c"QC function ClientConnect is missing");
    Con_Printf(c"%s connected\n".as_ptr(), (&raw const (*host()).name).cast::<core::ffi::c_char>());
    // (self is what ClientConnect left)
    *global::time() = sv.time as f32;
    execute((*functions).PutClientInServer, c"QC function PutClientInServer is missing");
}

/// SV_Spawn_f: the client has sent its name and colours. It gets the scores, lights and stats.
///
/// # Safety
/// host_client is a client, and a server is running.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_spawn() {
    if !(*host()).prespawned {
        Con_Print(c"Spawn not valid -- not yet prespawned\n".as_ptr());
        return;
    }
    if (*host()).spawned {
        Con_Print(c"Spawn not valid -- already spawned\n".as_ptr());
        return;
    }
    (*host()).spawned = true;
    // the name may change again in the first seconds
    (*host()).nametime = 0.0;
    enter_game();

    let client = host();
    if (*client).netconnection.is_null() {
        return;
    }
    let msg = &raw mut (*(*client).netconnection).message;
    let out = Out(msg);
    out.byte(SVC_TIME);
    out.float(sv.time as f32);
    for i in 0..svs.maxclients.max(0) as usize {
        let other = svs.clients.add(i);
        if !(*other).active {
            continue;
        }
        out.byte(SVC_UPDATENAME);
        out.byte(i as c_int);
        out.string((&raw const (*other).name).cast());
        out.byte(SVC_UPDATEFRAGS);
        out.byte(i as c_int);
        out.short((*other).frags);
        out.byte(SVC_UPDATECOLORS);
        out.byte(i as c_int);
        out.byte((*other).colors);
    }
    for i in 0..MAX_LIGHTSTYLES {
        let style = &raw const sv.lightstyles[i];
        if (*style)[0] != 0 {
            out.byte(SVC_LIGHTSTYLE);
            out.byte(i as c_int);
            out.string(style.cast());
        }
    }
    for (stat, value) in [
        (stats::TOTALSECRETS, *global::total_secrets()),
        (stats::TOTALMONSTERS, *global::total_monsters()),
        (stats::SECRETS, *global::found_secrets()),
        (stats::MONSTERS, *global::killed_monsters()),
    ] {
        out.byte(SVC_UPDATESTAT);
        out.byte(stat as c_int);
        out.long(int(value));
    }

    // the view angle, never with a roll: a game may have been saved while it expected the client to correct that
    let ent = (*client).edict;
    let angles = if sv.loadgame { *ent.v_angle() } else { *ent.angles() };
    out.byte(SVC_SETANGLE);
    out.angle(angles[0], sv.protocol);
    out.angle(angles[1], sv.protocol);
    out.angle(0.0, sv.protocol);
    clientdata::write(client, ent, msg, &mut [0; MAX_CL_STATS]);
    out.byte(SVC_SIGNONNUM);
    out.byte(3);
}

/// SV_Begin_f: the client is ready for entities
///
/// # Safety
/// host_client is a client.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_begin() {
    if !(*host()).spawned {
        Con_Print(c"Begin not valid -- not yet spawned\n".as_ptr());
        return;
    }
    if (*host()).begun {
        Con_Print(c"Begin not valid -- already begun\n".as_ptr());
        return;
    }
    (*host()).begun = true;
    check_rejoined();
}
