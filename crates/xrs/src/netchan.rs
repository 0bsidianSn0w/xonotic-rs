// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002 Mathieu Olivier
// Copyright (C) 2003-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/netconn.c, engine/lhnet.c, engine/hmac.c and engine/mdfour.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Networking (engine/netconn.c, with parts of lhnet.c, hmac.c and mdfour.c): the packet channel, connecting, the
//! server list, a server's answers to anybody's questions, and the remote console. Every byte sent and every state
//! change is the C's, as is the order of the calls back into the engine, rand() included.
//!
//! The engine's own state (cvars, cls, sv, svs) stays in C; `state` has its addresses. What arrives here comes from
//! strangers: packets are slices, and nothing is read past their end. Where the C did (see `infostring` and
//! `master`), the bytes behind the end count as zero.

/// addresses to and from text
pub mod address;
/// the packet channel: sending
pub mod channel;
/// the client: connecting, and replies of servers and masters
pub mod client;
/// command packets, on both sides
pub(crate) mod command;
/// engine functions called from here
pub(crate) mod engine;
/// the server's flood protection
pub mod flood;
/// key/value strings of the server info replies
pub mod infostring;
/// packets between the client and a server in the same program
pub mod loopback;
/// lists of servers from the master servers
pub mod master;
/// MD4 and HMAC-MD4
pub mod md4;
/// asking masters and servers, and the heartbeat
pub mod query;
/// NetQuake's requests to a server
pub(crate) mod quakeserver;
/// rcon passwords and the commands a restricted one allows
pub mod rcon;
/// the packet channel: receiving
pub mod receive;
/// server info replies, into the server list
pub mod reply;
/// the server: challenges, connects, questions
pub mod server;
/// the server list and what the engine keeps with it
pub mod slist;
/// our sockets
pub mod sockets;
/// addresses of the engine's globals and cvars
pub mod state;
/// the server's own info replies
pub mod status;
/// C strings, numbers and printf's paddings
pub(crate) mod text;
/// filtering and sorting the server list
pub mod view;
