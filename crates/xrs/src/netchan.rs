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

//! Networking without the sockets: the packet channel, the server list, answers to server queries, rcon passwords
//! and address text (replaces those parts of engine/netconn.c, lhnet.c, hmac.c and mdfour.c). Every byte sent and
//! every state change is the C's, as is the order of the calls back into the engine, rand() included.
//!
//! Sockets, encryption, DNS, the connection handshake and the timing of queries stay in C. What arrives here comes
//! from strangers: packets are slices, and nothing is read past their end. Where the C did (see `infostring` and
//! `master`), the bytes behind the end count as zero.

/// addresses to and from text
pub mod address;
/// the packet channel: sending
pub mod channel;
/// engine functions called from here
pub(crate) mod engine;
/// the server's flood protection
pub mod flood;
/// key/value strings of the server info replies
pub mod infostring;
/// lists of servers from the master servers
pub mod master;
/// MD4 and HMAC-MD4
pub mod md4;
/// rcon passwords and the commands a restricted one allows
pub mod rcon;
/// the packet channel: receiving
pub mod receive;
/// server info replies, into the server list
pub mod reply;
/// the server list and what the engine keeps with it
pub mod slist;
/// the server's own info replies
pub mod status;
/// C strings, numbers and printf's paddings
pub(crate) mod text;
/// filtering and sorting the server list
pub mod view;
