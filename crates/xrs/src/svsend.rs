// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_send.c, sv_user.c, and parts of sv_ents.c, sv_main.c and protocol.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The server's side of the connection: what each client is sent every frame, and what is done with what it sends.
//!
//! - `messages`: the frame: reliable changes to all, then one datagram per client; the queue of unreliable effects
//! - `prepare`: from the entities' fields to the states that may be sent
//! - `entities`: which of them one client gets; `see`: the traces that hide those behind walls
//! - `clientdata`, `stats`: a client's own fields
//! - `events`: text, particles, effects and sounds
//! - `read`: messages from a client; `moves`: its movement commands
//! - `physics`: player movement for games whose QuakeC has none
//! - `signon`, `connect`: connecting, spawning, leaving
//! - `precache`: numbers of models, sounds and particle effects; `baseline`: the entities' states at map start
//! - `types`, `engine`, `edict`, `num`: the server's structs, what is used of the engine, the program's fields, numbers
//!
//! Compatible bit for bit with the C: all bytes sent, the entities' fields, the order of calls into the engine and
//! QuakeC. Messages from clients are untrusted.
//!
//! The engine's side is engine/xrs_svsend.h with sv_send.c, sv_user.c, sv_ents.c, protocol.c and sv_main.c. The engine
//! leaves by longjmp on errors (Host_Error, also from QuakeC), so nothing here holds anything to drop when calling it.
//! As a callback may change anything, the server's structs are used through raw pointers and read again after calls.

mod baseline;
mod clientdata;
mod connect;
mod edict;
#[allow(non_upper_case_globals, clippy::missing_safety_doc)]
mod engine;
mod entities;
mod events;
mod messages;
mod moves;
mod num;
mod physics;
mod precache;
mod prepare;
mod read;
mod see;
mod signon;
mod stats;
mod types;

use core::ffi::c_int;

const PROTOCOL_DARKPLACES8: c_int = 1;
const PROTOCOL_DARKPLACES6: c_int = 3;
const PROTOCOL_DARKPLACES5: c_int = 4;
const PROTOCOL_DARKPLACES4: c_int = 5;
const PROTOCOL_DARKPLACES3: c_int = 6;
const PROTOCOL_DARKPLACES2: c_int = 7;
const PROTOCOL_DARKPLACES1: c_int = 8;
const PROTOCOL_QUAKEDP: c_int = 9;
const PROTOCOL_NEHAHRAMOVIE: c_int = 10;
const PROTOCOL_QUAKE: c_int = 11;
const PROTOCOL_QUAKEWORLD: c_int = 12;
const PROTOCOL_NEHAHRABJP: c_int = 13;
const PROTOCOL_NEHAHRABJP2: c_int = 14;
const PROTOCOL_NEHAHRABJP3: c_int = 15;

/// Quake's protocol and those that only differ in limits
fn is_quake(protocol: c_int) -> bool {
    matches!(protocol, PROTOCOL_QUAKEDP | PROTOCOL_NEHAHRAMOVIE | PROTOCOL_QUAKE)
}
fn is_bjp(protocol: c_int) -> bool {
    matches!(protocol, PROTOCOL_NEHAHRABJP..=PROTOCOL_NEHAHRABJP3)
}
/// Quake's and the BJP ones, not QuakeWorld
fn is_netquake(protocol: c_int) -> bool {
    is_quake(protocol) || is_bjp(protocol)
}

const GAME_HIPNOTIC: c_int = 1;
const GAME_ROGUE: c_int = 2;
const GAME_QUOTH: c_int = 3;
const GAME_NEXUIZ: c_int = 5;
const GAME_TENEBRAE: c_int = 13;
const GAME_VORETOURNAMENT: c_int = 32;

const SVC_NOP: c_int = 1;
const SVC_DISCONNECT: c_int = 2;
const SVC_UPDATESTAT: c_int = 3;
const SVC_SETVIEW: c_int = 5;
const SVC_SOUND: c_int = 6;
const SVC_TIME: c_int = 7;
const SVC_PRINT: c_int = 8;
const SVC_STUFFTEXT: c_int = 9;
const SVC_SETANGLE: c_int = 10;
const SVC_SERVERINFO: c_int = 11;
const SVC_LIGHTSTYLE: c_int = 12;
const SVC_UPDATENAME: c_int = 13;
const SVC_UPDATEFRAGS: c_int = 14;
const SVC_CLIENTDATA: c_int = 15;
const SVC_UPDATECOLORS: c_int = 17;
const SVC_PARTICLE: c_int = 18;
const SVC_DAMAGE: c_int = 19;
const SVC_SPAWNBASELINE: c_int = 22;
const SVC_SIGNONNUM: c_int = 25;
const SVC_CDTRACK: c_int = 32;
const SVC_DOWNLOADDATA: c_int = 50;
const SVC_EFFECT: c_int = 52;
const SVC_EFFECT2: c_int = 53;
const SVC_PRECACHE: c_int = 54;
const SVC_SPAWNBASELINE2: c_int = 55;

const FL_MONSTER: c_int = 32;
const FL_ONGROUND: c_int = 512;
const FL_WATERJUMP: c_int = 2048;

const SOLID_BSP: f32 = 4.0;
const MOVETYPE_NONE: f32 = 0.0;
const MOVETYPE_WALK: f32 = 3.0;
const MOVETYPE_STEP: f32 = 4.0;
const MOVETYPE_NOCLIP: f32 = 8.0;

const EF_BRIGHTFIELD: u32 = 1;
const EF_MUZZLEFLASH: u32 = 2;
const EF_BRIGHTLIGHT: u32 = 4;
const EF_DIMLIGHT: u32 = 8;
const EF_NODRAW: u32 = 16;
const EF_ADDITIVE: u32 = 32;
const EF_BLUE: u32 = 64;
const EF_RED: u32 = 128;
const EF_FULLBRIGHT: u32 = 512;
const EF_FLAME: u32 = 1024;
const EF_STARDUST: u32 = 2048;
const EF_NODEPTHTEST: u32 = 8192;
const EF_LOWPRECISION: u32 = 4194304;
const EF_ROTATE: u32 = 134217728;

const RENDER_STEP: u8 = 1;
const RENDER_GLOWTRAIL: u8 = 2;
const RENDER_VIEWMODEL: u8 = 4;
const RENDER_EXTERIORMODEL: u8 = 8;
const RENDER_LOWPRECISION: u8 = 16;
const RENDER_COLORMAPPED: u8 = 32;
const RENDER_COMPLEXANIMATION: u8 = 128;

/// entity_state_t.active
const ACTIVE_NETWORK: u8 = 1;
const ACTIVE_SHARED: u8 = 2;

const MAX_PACKETFRAGMENT: c_int = 1024;
/// the most PVS clusters an entity remembers
const MAX_ENTITYCLUSTERS: c_int = 16;
