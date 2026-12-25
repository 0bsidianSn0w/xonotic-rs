// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_main.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Clients that come and go: their first message, their struct, and what the others are told

use super::edict::{execute_for, global, prog, string, Ed};
use super::engine::*;
use super::num::{int, Out};
use super::types::*;
use super::*;
use crate::netchan::channel::NetConn;
use crate::sys::sizebuf_t;
use core::ffi::c_char;
use core::ptr::null_mut;

/// Frees the databases of sent entities. (The C leaves the pointers, and uses and frees them again if the next map has
/// another protocol.)
unsafe fn free_databases(client: *mut Client) {
    let client = &mut *client;
    if !client.entitydatabase.is_null() {
        EntityFrame_FreeDatabase(client.entitydatabase);
        client.entitydatabase = null_mut();
    }
    if !client.entitydatabase4.is_null() {
        EntityFrame4_FreeDatabase(client.entitydatabase4);
        client.entitydatabase4 = null_mut();
    }
    if !client.entitydatabase5.is_null() {
        EntityFrame5_FreeDatabase(client.entitydatabase5);
        client.entitydatabase5 = null_mut();
    }
}

/// Forgets what the client has been sent, for a new map or a new client
unsafe fn reset_networking(client: *mut Client) {
    free_databases(client);
    (*client).stats = [0; MAX_CL_STATS];
    (*client).statsdeltabits = [0; MAX_CL_STATS / 8];
    match sv.protocol {
        p if is_netquake(p) => {}
        PROTOCOL_DARKPLACES3..=PROTOCOL_DARKPLACES1 => (*client).entitydatabase = EntityFrame_AllocDatabase(sv_mempool),
        PROTOCOL_DARKPLACES4 => (*client).entitydatabase4 = EntityFrame4_AllocDatabase(sv_mempool),
        _ => (*client).entitydatabase5 = EntityFrame5_AllocDatabase(sv_mempool),
    }

    // CSQC entities
    let count = (*prog()).max_edicts.clamp(0, MAX_EDICTS as c_int) as usize;
    (&raw mut (*client).csqcentityscope).cast::<u8>().write_bytes(0, count);
    core::slice::from_raw_parts_mut((&raw mut (*client).csqcentitysendflags).cast::<u32>(), count).fill(0xFFFFFF);
    for frame in &mut (*client).csqcentityframehistory {
        frame.num = 0;
        frame.framenum = -1;
    }
    (*client).csqcnumedicts = 0;
    (*client).csqcentityframehistory_next = 0;
}

/// a text of up to N-1 bytes made by dpsnprintf
macro_rules! format {
    ($size:literal, $fmt:literal $(, $arg:expr)*) => {{
        let mut buffer = [0 as c_char; $size];
        dpsnprintf(buffer.as_mut_ptr(), $size, $fmt.as_ptr() $(, $arg)*);
        buffer
    }};
}

unsafe fn stufftext(out: Out, text: *const c_char) {
    out.byte(SVC_STUFFTEXT);
    out.string(text);
}

/// Which csprogs.dat the client needs, and what it executes at the start
unsafe fn write_csqc(client: *mut Client, out: Out) {
    let name = (&raw const sv.csqc_progname).cast::<c_char>();
    Con_DPrintf(c"sending csqc info to client (\"%s\" with size %i and crc %i)\n".as_ptr(), name, sv.csqc_progsize, sv.csqc_progcrc);
    stufftext(out, format!(1024, c"csqc_progname %s\n", name).as_ptr());
    stufftext(out, format!(1024, c"csqc_progsize %i\n", sv.csqc_progsize).as_ptr());
    stufftext(out, format!(1024, c"csqc_progcrc %i\n", sv.csqc_progcrc).as_ptr());
    if !(*client).sv_demo_file.is_null() {
        xrs_svsend_demoprogs(client);
    }
    let init = string(*global::SV_InitCmd());
    if !init.is_null() {
        stufftext(out, format!(1024, c"%s\n", init).as_ptr());
    }
}

/// The names of the models or sounds from 1 on, ended by an empty one
unsafe fn write_names(out: Out, names: *const Name, count: usize) {
    for i in 1..count {
        let name = names.add(i).cast::<c_char>();
        if *name == 0 {
            break;
        }
        out.string(name);
    }
    out.byte(0);
}

/// SV_SendServerinfo: the first message to a client, when it connects and for every new map
///
/// # Safety
/// `client` is one of svs.clients and has a connection.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_serverinfo(client: *mut Client) {
    // entities move in memory with a new map
    (*client).edict = Ed::of(client.offset_from(svs.clients) as c_int + 1);
    (*client).weaponmodel[0] = 0;
    (*client).weaponmodelindex = 0;
    (*client).latestframenum = 0;
    // so that the time before can't be used for faster movement
    (*client).cmd.time = sv.time;
    reset_networking(client);

    let connection = (*client).netconnection;
    let out = Out(&raw mut (*connection).message);
    out.clear();
    out.byte(SVC_PRINT);
    out.string(format!(128, c"\nServer: %s (progs %i crc)\n", (&raw const engineversion).cast::<c_char>(), (*prog()).filecrc as c_int).as_ptr());

    // one demo for each map
    SV_StopDemoRecording(client);
    if sv_autodemo_perclient.integer != 0 {
        xrs_svsend_autodemo(client);
    }
    if sv.csqc_progname[0] != 0 {
        write_csqc(client, out);
    }
    // also without downloads: csprogs.dat is sent anyway
    stufftext(out, c"cl_serverextension_download 2\n".as_ptr());
    let save = host();
    host_client = client;
    Curl_SendRequirements();
    host_client = save;

    out.byte(SVC_SERVERINFO);
    out.long(Protocol_NumberForEnum(sv.protocol));
    out.byte(svs.maxclients);
    // GAME_DEATHMATCH or GAME_COOP
    out.byte((coop.integer == 0 && deathmatch.integer != 0) as c_int);
    let world = Ed::world();
    out.string(string(*world.message()));
    write_names(out, (&raw const sv.model_precache).cast(), MAX_MODELS);
    write_names(out, (&raw const sv.sound_precache).cast(), MAX_SOUNDS);
    let music = int(*world.sounds());
    out.byte(SVC_CDTRACK);
    out.byte(music);
    out.byte(music);
    (*client).clientcamera = (*client).edict.num();
    out.byte(SVC_SETVIEW);
    out.short((*client).clientcamera);
    out.byte(SVC_SIGNONNUM);
    out.byte(1);

    // prespawn, spawn and begin come next. sendsignon: this message is sent, then nothing reliable until prespawn
    (*client).prespawned = false;
    (*client).spawned = false;
    (*client).begun = false;
    (*client).sendsignon = 1;
    (&raw mut (*client).cmd).write_bytes(0, 1);
    (*client).movesequence = 0;
    (*client).movement_highestsequence_seen = 0;
    (*client).movement_count = [0; NETGRAPH_PACKETS];
    (*client).ping = 0.0;
    // it may take the client long to load the map
    (*connection).timeout = realtime() + net_connecttimeout.value as f64;
}

/// SV_ConnectClient: a new client (without a connection: a bot)
///
/// # Safety
/// A server is running, `clientnum` is below svs.maxclients.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_connect(clientnum: c_int, connection: *mut NetConn) {
    let client = svs.clients.offset(clientnum as isize);
    // a loaded game has these already
    let parms = (*client).spawn_parms;
    client.write_bytes(0, 1);
    if sv.loadgame {
        (*client).spawn_parms = parms;
    }
    (*client).active = true;
    (*client).netconnection = connection;
    xrs_svsend_connected(client);

    strlcpy(&raw mut (*client).name, c"unconnected".as_ptr(), c"SV_ConnectClient");
    strlcpy(&raw mut (*client).old_name, c"unconnected".as_ptr(), c"SV_ConnectClient");
    (*client).edict = Ed::of(clientnum.wrapping_add(1));
    if !connection.is_null() {
        // SV_SendClientMessages looks for overflows
        (*connection).message.allowoverflow = true;
    }
    (*client).unreliablemsg.data = (&raw mut (*client).unreliablemsg_data).cast();
    (*client).unreliablemsg.maxsize = NET_MAXMESSAGE as c_int;
    // until the client sends its own
    (*client).rate = 1000000000;
    (*client).connecttime = realtime();

    if !sv.loadgame {
        // self is the world, so that wrong code in SetNewParms is noticed
        execute_for(0, (*prog()).funcoffsets.SetNewParms, c"QC function SetNewParms is missing");
        (*client).spawn_parms = *global::parm1();
        PRVM_ED_ClearEdict(prog(), (*client).edict);
    }
    if !(*client).netconnection.is_null() {
        xrs_svsend_serverinfo(client);
    } else {
        // the QuakeC sets up a bot itself
        (*client).begun = true;
        (*client).spawned = true;
        (*client).prespawned = true;
    }
}

/// Closes host_client's download, if there is one
pub(super) unsafe fn close_download() {
    let client = host();
    FS_Close((*client).download_file);
    (*client).download_file = null_mut();
    (*client).download_name[0] = 0;
    (*client).download_expectedposition = 0;
    (*client).download_started = false;
}

/// Tells the client why, three times as nothing is sent again
unsafe fn send_disconnect(reason: *const c_char) {
    // (the reason can have 511 characters)
    let mut data = [0u8; 520];
    let mut buf = sizebuf_t { allowoverflow: false, overflowed: false, data: data.as_mut_ptr(), maxsize: 520, cursize: 0, readcount: 0, badread: false };
    let buf = &raw mut buf;
    Out(buf).byte(SVC_DISCONNECT);
    if !reason.is_null() {
        if sv.protocol == PROTOCOL_DARKPLACES8 {
            Out(buf).string(reason);
        } else {
            events::xrs_svsend_clientprint(format!(1024, c"%s\n", reason).as_ptr());
        }
    }
    for _ in 0..3 {
        NetConn_SendUnreliableMessage((*host()).netconnection, buf, sv.protocol, 10000, 0, false);
    }
}

/// The game goes on when all players of a loaded one are back.
pub(super) unsafe fn check_rejoined() {
    if !sv.loadgame {
        return;
    }
    let mut clients = (0..svs.maxclients.max(0) as usize).map(|i| svs.clients.add(i));
    if clients.all(|c| !(*c).active || (*c).spawned) {
        Con_Printf(c"Loaded game, everyone rejoined - unpausing\n".as_ptr());
        sv.paused = false;
        sv.loadgame = false;
    }
}

/// SV_DropClient for host_client. `leaving`: it knows already. `reason`: null or a text of up to 511 characters.
pub(super) unsafe fn drop_client(leaving: bool, reason: *const c_char) {
    let name = (&raw const (*host()).name).cast::<c_char>();
    Con_Printf(c"Client \"%s\" dropped".as_ptr(), name);
    if reason.is_null() {
        Con_Printf(c" \n".as_ptr());
    } else {
        Con_Printf(c" (%s)\n".as_ptr(), reason);
    }
    SV_StopDemoRecording(host());
    // (it may be from another map)
    let number = host().offset_from(svs.clients) as c_int;
    (*host()).edict = Ed::of(number + 1);
    if !(*host()).netconnection.is_null() && !leaving {
        send_disconnect(reason);
    }

    // not if the server is ending because of an error in the QuakeC
    if (*host()).clientconnectcalled && sv.active && !(*host()).edict.0.is_null() {
        let save = *global::self_();
        (*host()).clientconnectcalled = false;
        execute_for((*host()).edict.num(), (*prog()).funcoffsets.ClientDisconnect, c"QC function ClientDisconnect is missing");
        *global::self_() = save;
    }

    if !(*host()).netconnection.is_null() {
        NetConn_Close((*host()).netconnection);
        (*host()).netconnection = null_mut();
        let name = (&raw const (*host()).name).cast::<c_char>();
        let text = if reason.is_null() { format!(1024, c"\x03^3%s left the game\n", name) } else { format!(1024, c"\x03^3%s left the game (%s)\n", name, reason) };
        events::xrs_svsend_broadcastprint(text.as_ptr());
    }
    if !(*host()).download_file.is_null() {
        Con_DPrintf(c"Download of %s aborted when %s dropped\n".as_ptr(), (&raw const (*host()).download_name).cast::<c_char>(), (&raw const (*host()).name).cast::<c_char>());
        close_download();
    }

    // the scoreboard of the others
    let client = host();
    (*client).name[0] = 0;
    (*client).colors = 0;
    (*client).frags = 0;
    let number = client.offset_from(svs.clients) as c_int;
    let all = Out(&raw mut sv.reliable_datagram);
    all.byte(SVC_UPDATENAME);
    all.byte(number);
    all.string((&raw const (*client).name).cast());
    all.byte(SVC_UPDATECOLORS);
    all.byte(number);
    all.byte((*client).colors);
    all.byte(SVC_UPDATEFRAGS);
    all.byte(number);
    all.short((*client).frags);

    free_databases(client);
    if sv.active {
        PRVM_ED_ClearEdict(prog(), (*host()).edict);
    }
    host().write_bytes(0, 1);
    // the master server needs the number of players
    NetConn_Heartbeat(1);
    check_rejoined();
}

/// SV_DropClient with the finished reason
///
/// # Safety
/// host_client is a client; `reason` is null or a string.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_drop(leaving: bool, reason: *const c_char) {
    drop_client(leaving, reason);
}

/// SV_SaveSpawnparms: what the players take to the next map
///
/// # Safety
/// A server is running.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_savespawnparms() {
    svs.serverflags = int(*global::serverflags());
    host_client = svs.clients;
    let mut i = 0;
    while i < svs.maxclients {
        if (*host()).active {
            execute_for((*host()).edict.num(), (*prog()).funcoffsets.SetChangeParms, c"QC function SetChangeParms is missing");
            (*host()).spawn_parms = *global::parm1();
        }
        host_client = host_client.add(1);
        i += 1;
    }
}

