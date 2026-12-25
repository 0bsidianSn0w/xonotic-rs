// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_send.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! One server frame's messages: changes for everybody first, then a datagram for each client, as big as its rate allows

use super::connect::drop_client;
use super::edict::{prog, string, Ed};
use super::engine::*;
use super::num::*;
use super::types::{Client, MAX_CL_STATS, MAX_QPATH, NET_MAXMESSAGE};
use super::*;
use crate::netchan::address::LOOP;
use crate::sys::{prvm_prog_t, sizebuf_t};
use core::ffi::{c_char, CStr};

const NET_MINRATE: c_int = 1000;
/// the most a packet has if it is limited
const PACKET: c_int = 1400;

/// SV_FlushBroadcastMessages: queues what is in sv.datagram for each client that is in the game and has room for it
pub(super) unsafe fn flush_broadcast() {
    let size = sv.datagram.cursize;
    if size <= 0 {
        return;
    }
    for i in 0..svs.maxclients.max(0) as usize {
        let client = svs.clients.add(i);
        let queue = &raw mut (*client).unreliablemsg;
        let points = (*client).unreliablemsg_splitpoints;
        if !(*client).begun || (*client).netconnection.is_null() || (*queue).cursize + size > (*queue).maxsize || points as usize >= (*client).unreliablemsg_splitpoint.len() {
            continue;
        }
        Out(queue).bytes(sv.datagram.data, size);
        (*client).unreliablemsg_splitpoint[points as usize] = (*queue).cursize;
        (*client).unreliablemsg_splitpoints = points + 1;
    }
    sv.datagram.cursize = 0;
}

/// SV_FlushBroadcastMessages
///
/// # Safety
/// The server's structs are set up.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_flushbroadcast() {
    flush_broadcast();
}

/// SV_WriteUnreliableMessages: moves as many of the queued messages as fit into `out`
unsafe fn write_unreliable(client: *mut Client, out: Out, maxsize: c_int, maxsize2: c_int) {
    let client = &mut *client;
    if client.unreliablemsg_splitpoints <= 0 {
        return;
    }
    let points = &mut client.unreliablemsg_splitpoint[..client.unreliablemsg_splitpoints as usize];
    let size = out.size();
    // always the first one, so that a very big one gets through whatever the rate
    let count = 1 + points[1..].iter().take_while(|&&p| size + p <= maxsize).count();
    let maxsize = if count == 1 { maxsize2 } else { maxsize };
    let split = points[count - 1];
    // one that never fits into a packet is lost
    let queue = &mut client.unreliablemsg;
    if size + split <= maxsize {
        out.bytes(queue.data, split);
    }
    queue.cursize -= split;
    if queue.cursize > 0 {
        core::ptr::copy(queue.data.add(split as usize), queue.data, queue.cursize as usize);
    }
    points.copy_within(count.., 0);
    let left = points.len() - count;
    for p in &mut points[..left] {
        *p -= split;
    }
    client.unreliablemsg_splitpoints = left as c_int;
}

/// How much goes into a packet of a client: normally, and at most
struct Limits {
    size: c_int,
    max: c_int,
    rate: c_int,
}

unsafe fn limits(client: *mut Client) -> Limits {
    let maxrate = sv_maxrate.integer.max(NET_MINRATE);
    if sv_maxrate.integer != maxrate {
        Cvar_SetValueQuick(&raw mut sv_maxrate, maxrate as f32);
    }
    // the client's rate decides when the next packet may be sent
    let mut rate = bound(NET_MINRATE, (*client).rate, maxrate);
    let connection = (*host()).netconnection;

    let (mut size, mut max) = match sv.protocol {
        // no limit, or things would be missing. Packets are only sent less often.
        PROTOCOL_QUAKEDP..=PROTOCOL_NEHAHRABJP3 => (1024, 1024),
        PROTOCOL_DARKPLACES4..=PROTOCOL_DARKPLACES1 => (NET_MAXMESSAGE as c_int, NET_MAXMESSAGE as c_int),
        _ => {
            // the time since the last packet can be made up for, up to the length of a burst, with some kept in reserve
            let burst = (*host()).rate_burstsize as f64 / (*client).rate as f64 * (1.0 - net_burstreserve.value) as f64;
            let time = boundd(0.0, realtime() - (*connection).cleartime, burst) + sys_ticrate.value as f64;
            // without the 28 bytes of the UDP header
            let size = int_f64(rate as f64 * time).wrapping_sub(28);
            // CSQC entities easily need more than the minimum, so the limit can be left out for games with them
            let unlimited = match net_usesizelimit.integer {
                1 => sv.csqc_progsize > 0,
                mode => mode < 1,
            };
            (if unlimited { PACKET } else { bound(128, size, PACKET) }, PACKET)
        }
    };
    if (*connection).peeraddress.kind == LOOP && host_limitlocal.integer == 0 {
        (size, max) = (NET_MAXMESSAGE as c_int, NET_MAXMESSAGE as c_int);
        rate = 1000000000;
    }
    // the other half is for the download
    if !(*host()).download_file.is_null() {
        size /= 2;
    }
    Limits { size, max, rate }
}

/// Adds the next part of a download, if there is one and it fits
unsafe fn write_download(out: Out, limits: &Limits) {
    let room = (limits.size * 2).min(limits.max) - out.size() - 7;
    let client = host();
    if (*client).download_file.is_null() || !(*client).download_started || room <= 0 {
        return;
    }
    let mut data = [0u8; PACKET as usize];
    let start = FS_Tell((*client).download_file);
    let size = FS_Read((*client).download_file, data.as_mut_ptr().cast(), room.min(PACKET) as usize) as c_int;
    // empty parts are sent at the end of the file: the client's answers to them show if a part before got lost
    out.byte(SVC_DOWNLOADDATA);
    out.long(start as c_int);
    out.short(size);
    if size > 0 {
        out.bytes(data.as_ptr(), size.min(PACKET));
    }
}

static mut BUFFER: [u8; NET_MAXMESSAGE] = [0; NET_MAXMESSAGE];

/// SV_SendClientDatagram
unsafe fn send_datagram(client: *mut Client) {
    // not before the last packet is through at the client's rate
    if !NetConn_CanSend((*client).netconnection) {
        return;
    }
    let limits = limits(client);
    let mut msg = sizebuf_t { allowoverflow: false, overflowed: false, data: (&raw mut BUFFER).cast(), maxsize: NET_MAXMESSAGE as c_int, cursize: 0, readcount: 0, badread: false };
    let msg = &raw mut msg;
    let out = Out(msg);

    if (*host()).begun {
        out.byte(SVC_TIME);
        out.float(sv.time as f32);
        let mut stats = [0; MAX_CL_STATS];
        clientdata::write(client, (*client).edict, msg, &mut stats);
        VM_SV_UpdateCustomStats(client, (*client).edict, msg, stats.as_mut_ptr());
        stats::update(&stats);
        // effects get half of the room
        if (*client).unreliablemsg.cursize != 0 {
            write_unreliable(client, out, limits.size / 2, limits.max);
        }
        entities::write_entities(client, (*client).edict, msg, limits.size);
    } else if realtime() > (*client).keepalivetime {
        // still loading, or downloading
        (*client).keepalivetime = realtime() + 5.0;
        out.byte(SVC_NOP);
    }
    write_download(out, &limits);

    let connection = (*client).netconnection;
    // the reliable message goes into the demo once: when the last one has arrived
    if (*client).sendsignon != 2 && (*connection).send_message_length == 0 {
        SV_WriteDemoMessage(client, &raw mut (*connection).message, false);
    }
    SV_WriteDemoMessage(client, msg, false);
    NetConn_SendUnreliableMessage((*client).netconnection, msg, sv.protocol, limits.rate, (*client).rate_burstsize, (*client).sendsignon == 2);
    if (*client).sendsignon == 1 && (*(*client).netconnection).message.cursize == 0 {
        // nothing reliable until the client sends prespawn
        (*client).sendsignon = 2;
    }
}

/// Copies a string of the program to a field of the client, unless that is where it is already
#[inline(always)]
unsafe fn copy_name(dst: *mut [c_char; MAX_QPATH], num: c_int) {
    let mut s = string(num);
    if s.is_null() {
        s = c"".as_ptr();
    }
    if s != dst.cast_const().cast() {
        strlcpy(dst, s, c"SV_UpdateToReliableMessages");
    }
}

/// The view entity of host_client, if its QuakeC has set one
unsafe fn update_camera(ent: Ed) {
    let camera = *ent.clientcamera();
    if camera <= 0 {
        return;
    }
    let client = host();
    let exists = camera < (*prog()).max_edicts && !Ed::of(camera).free();
    let camera = if exists { camera } else { ent.num() };
    let old = (*client).clientcamera;
    (*client).clientcamera = camera;
    if old != camera && !(*client).netconnection.is_null() {
        let out = Out(&raw mut (*(*client).netconnection).message);
        out.byte(SVC_SETVIEW);
        out.short(camera);
    }
}

/// SV_UpdateToReliableMessages: names, colours, scores. What has changed goes to everybody, with what else is in
/// sv.reliable_datagram.
unsafe fn update_reliable() {
    let prog: *mut prvm_prog_t = prog();
    let all = Out(&raw mut sv.reliable_datagram);
    host_client = svs.clients;
    let mut i = 0;
    while i < svs.maxclients {
        let client = host();
        (*client).edict = Ed::of(i + 1);

        // the fields point to the client's own strings afterwards, which stay
        copy_name(&raw mut (*client).name, *(*client).edict.netname());
        SV_Name(i);

        let ent = (*client).edict;
        (*client).colors = int(*ent.clientcolors());
        if (*client).old_colors != (*client).colors {
            (*client).old_colors = (*client).colors;
            all.byte(SVC_UPDATECOLORS);
            all.byte(i);
            all.byte((*client).colors);
        }

        copy_name(&raw mut (*client).playermodel, *ent.playermodel());
        let num = PRVM_SetEngineString(prog, (&raw const (*client).playermodel).cast());
        *ent.playermodel() = num;
        copy_name(&raw mut (*client).playerskin, *ent.playerskin());
        let num = PRVM_SetEngineString(prog, (&raw const (*client).playerskin).cast());
        *ent.playerskin() = num;

        update_camera(ent);

        (*client).frags = int(*ent.frags());
        if matches!(gamemode, GAME_NEXUIZ | GAME_VORETOURNAMENT) && !(*client).begun && !(*client).netconnection.is_null() {
            (*client).frags = -666;
        }
        if (*client).old_frags != (*client).frags {
            (*client).old_frags = (*client).frags;
            all.byte(SVC_UPDATEFRAGS);
            all.byte(i);
            all.short((*client).frags);
        }
        host_client = host_client.add(1);
        i += 1;
    }

    // also to those who are connected but not in the game yet
    for i in 0..svs.maxclients.max(0) as usize {
        let client = svs.clients.add(i);
        if !(*client).netconnection.is_null() && ((*client).begun || (*client).clientconnectcalled) {
            Out(&raw mut (*(*client).netconnection).message).bytes(sv.reliable_datagram.data, sv.reliable_datagram.cursize);
        }
    }
    all.clear();
}

/// SV_CleanupEnts: muzzle flashes last one frame
unsafe fn clear_muzzleflashes() {
    let (ents, count) = ((*prog()).edicts, (*prog()).num_edicts.max(1) as usize);
    let offset = (*prog()).fieldoffsets.effects as isize;
    for e in 1..count {
        let effects = (*ents.add(e)).fields.fp.offset(offset);
        let old = *effects;
        let new = (int(old) & !(EF_MUZZLEFLASH as c_int)) as f32;
        // only the few that change are written
        if new.to_bits() != old.to_bits() {
            *effects = new;
        }
    }
}

/// SV_SendClientMessages
///
/// # Safety
/// A server is running.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_clientmessages() {
    if sv.protocol == PROTOCOL_QUAKEWORLD {
        Sys_Error(c"SV_SendClientMessages: no quakeworld support\n".as_ptr());
    }
    flush_broadcast();
    update_reliable();

    let mut prepared = false;
    host_client = svs.clients;
    let mut i = 0;
    while i < svs.maxclients {
        let client = host();
        if (*client).active && !(*client).netconnection.is_null() {
            if (*(*client).netconnection).message.overflowed {
                drop_client(true, REASON.as_ptr());
            } else {
                if !prepared {
                    prepared = true;
                    prepare::prepare_entities();
                }
                send_datagram(client);
            }
        }
        host_client = host_client.add(1);
        i += 1;
    }
    clear_muzzleflashes();
}

const REASON: &CStr = c"Buffer overflow in net message";
