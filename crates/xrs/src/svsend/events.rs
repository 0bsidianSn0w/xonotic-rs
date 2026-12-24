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

//! Things that happen: text, particles, effects and sounds. They wait in sv.datagram until they go to every client.

use super::edict::{Ed, V3};
use super::engine::*;
use super::messages::flush_broadcast;
use super::num::*;
use super::precache::sound_index;
use super::*;
use core::ffi::c_char;

const DEFAULT_VOLUME: c_int = 255;
const DEFAULT_ATTENUATION: f32 = 1.0;

const SND_VOLUME: c_int = 1;
const SND_ATTENUATION: c_int = 1 << 1;
const SND_LARGEENTITY: c_int = 1 << 3;
const SND_LARGESOUND: c_int = 1 << 4;
const SND_SPEEDUSHORT4000: c_int = 1 << 5;

/// sv.datagram, if a message of `size` bytes still fits into a packet with it
#[inline(always)]
unsafe fn datagram(size: c_int) -> Option<Out> {
    (sv.datagram.cursize <= MAX_PACKETFRAGMENT - size).then(|| Out(&raw mut sv.datagram))
}

/// SV_ClientPrint
///
/// # Safety
/// host_client is a client, `msg` a string that isn't part of its messages.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_clientprint(msg: *const c_char) {
    if !(*host()).netconnection.is_null() {
        let out = Out(&raw mut (*(*host()).netconnection).message);
        out.byte(SVC_PRINT);
        out.string(msg);
    }
}

/// SV_ClientCommands with the finished text
///
/// # Safety
/// As `xrs_svsend_clientprint`, and the client has a connection.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_clientcommands(text: *const c_char) {
    let out = Out(&raw mut (*(*host()).netconnection).message);
    out.byte(SVC_STUFFTEXT);
    out.string(text);
}

/// SV_BroadcastPrint
///
/// # Safety
/// The server's structs are set up, `msg` is a string.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_broadcastprint(msg: *const c_char) {
    let mut i = 0;
    while i < svs.maxclients {
        let client = svs.clients.add(i as usize);
        if (*client).active && !(*client).netconnection.is_null() {
            let out = Out(&raw mut (*(*client).netconnection).message);
            out.byte(SVC_PRINT);
            out.string(msg);
        }
        i += 1;
    }
    if sv_echobprint.integer != 0 && host_isclient.integer == 0 {
        Con_Print(msg);
    }
}

/// SV_StartParticle
///
/// # Safety
/// The server's structs are set up, the vectors are valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_particle(org: *const V3, dir: *const V3, color: c_int, count: c_int) {
    let Some(out) = datagram(18) else { return };
    out.byte(SVC_PARTICLE);
    for c in *org {
        out.coord(c, sv.protocol);
    }
    for d in *dir {
        out.byte(int(boundf(-128.0, d * 16.0, 127.0)));
    }
    out.byte(count);
    out.byte(color);
    flush_broadcast();
}

/// SV_StartEffect
///
/// # Safety
/// As `xrs_svsend_particle`.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_effect(org: *const V3, modelindex: c_int, startframe: c_int, framecount: c_int, framerate: c_int) {
    let large = modelindex >= 256 || startframe >= 256;
    let Some(out) = datagram(if large { 19 } else { 17 }) else { return };
    out.byte(if large { SVC_EFFECT2 } else { SVC_EFFECT });
    for c in *org {
        out.coord(c, sv.protocol);
    }
    if large {
        out.short(modelindex);
        out.short(startframe);
    } else {
        out.byte(modelindex);
        out.byte(startframe);
    }
    out.byte(framecount);
    out.byte(framerate);
    flush_broadcast();
}

/// The start of a sound message: its flags, and what they announce
unsafe fn sound_head(out: Out, field_mask: c_int, volume: c_int, attenuation: f32, speed4000: c_int) {
    out.byte(SVC_SOUND);
    out.byte(field_mask);
    if field_mask & SND_VOLUME != 0 {
        out.byte(volume);
    }
    if field_mask & SND_ATTENUATION != 0 {
        out.byte(int(attenuation * 64.0));
    }
    if field_mask & SND_SPEEDUSHORT4000 != 0 {
        out.short(speed4000);
    }
}

fn field_mask(volume: c_int, attenuation: f32, speed4000: c_int, sound: c_int) -> c_int {
    let flag = |set: bool, bit: c_int| if set { bit } else { 0 };
    flag(volume != DEFAULT_VOLUME, SND_VOLUME)
        | flag(attenuation != DEFAULT_ATTENUATION, SND_ATTENUATION)
        | flag(speed4000 != 0 && speed4000 != 4000, SND_SPEEDUSHORT4000)
        | flag(sound >= 256, SND_LARGESOUND)
}

/// SV_StartSound: a sound of an entity. Channels: 0 is any free one, on the others a new sound ends the old one.
///
/// # Safety
/// The server's structs are set up, `entity` is one of its entities, `sample` a string.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_sound(entity: Ed, channel: c_int, sample: *const c_char, volume: c_int, attenuation: f32, reliable: bool, speed: f32) {
    if !(0..=255).contains(&volume) {
        Con_Printf(c"SV_StartSound: volume = %i\n".as_ptr(), volume);
        return;
    }
    if attenuation < 0.0 || attenuation > 4.0 {
        Con_Printf(c"SV_StartSound: attenuation = %f\n".as_ptr(), attenuation as f64);
        return;
    }
    // IS_CHAN
    if !(-128..=127).contains(&channel) {
        Con_Printf(c"SV_StartSound: channel = %i\n".as_ptr(), channel);
        return;
    }
    // (that of the datagram for reliable ones too)
    let Some(datagram) = datagram(21) else { return };
    let out = if reliable { Out(&raw mut sv.reliable_datagram) } else { datagram };

    let sound = sound_index(sample, 1);
    if sound == 0 {
        return;
    }
    let ent = entity.num();
    let speed4000 = floor_int(speed * 4000.0 + 0.5);
    let mut mask = field_mask(volume, attenuation, speed4000, sound);
    if ent >= 8192 || !(0..=7).contains(&channel) {
        mask |= SND_LARGEENTITY;
    }

    sound_head(out, mask, volume, attenuation, speed4000);
    if mask & SND_LARGEENTITY != 0 {
        out.short(ent);
        out.byte(channel);
    } else {
        out.short(ent << 3 | channel);
    }
    if mask & SND_LARGESOUND != 0 || matches!(sv.protocol, PROTOCOL_NEHAHRABJP2 | PROTOCOL_NEHAHRABJP3) {
        out.short(sound);
    } else {
        out.byte(sound);
    }
    for i in 0..3 {
        out.coord(entity.middle(i), sv.protocol);
    }
    if !reliable {
        flush_broadcast();
    }
}

/// SV_StartPointSound: a sound at a place, sent as one of the world on channel 0
///
/// # Safety
/// The server's structs are set up, `origin` is valid, `sample` a string.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_pointsound(origin: *const V3, sample: *const c_char, volume: c_int, attenuation: f32, speed: f32) {
    if !(0..=255).contains(&volume) {
        Con_Printf(c"SV_StartPointSound: volume = %i\n".as_ptr(), volume);
        return;
    }
    if attenuation < 0.0 || attenuation > 4.0 {
        Con_Printf(c"SV_StartPointSound: attenuation = %f\n".as_ptr(), attenuation as f64);
        return;
    }
    let Some(out) = datagram(21) else { return };
    let sound = sound_index(sample, 1);
    if sound == 0 {
        return;
    }
    // (40, where SV_StartSound has 4000, is what the C has)
    let speed4000 = int(speed * 40.0);
    let mask = field_mask(volume, attenuation, speed4000, sound);
    sound_head(out, mask, volume, attenuation, speed4000);
    out.short(0);
    if mask & SND_LARGESOUND != 0 {
        out.short(sound);
    } else {
        out.byte(sound);
    }
    for c in *origin {
        out.coord(c, sv.protocol);
    }
    flush_broadcast();
}
