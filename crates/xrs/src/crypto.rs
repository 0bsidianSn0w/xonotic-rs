// Copyright (C) 2010-2015 Rudolf Polzer (divVerent)
// Copyright (C) 2010-2020 Ashley Rose Hale (LadyHavoc)
// Copyright (C) 2010-2026 DarkPlaces contributors
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/crypto.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Keys and encryption of connections (engine/crypto.c): the packets with which a client and a server prove to each
//! other who they are, the server keys a client remembers, and encrypting the packets of a connection. All of the
//! cryptography is done by the libraries d0_blind_id and d0_rijndael, which crypto.c loads; it also keeps the players'
//! and servers' own keys (files, commands, and asking for a signature). What is said when is described in crypto.h.

/// what crypto.c has and does for this port
pub mod engine;
/// what client and server have in common in a handshake
pub(crate) mod handshake;
/// the client's side of the handshake
pub mod client;
/// known keys of servers
pub mod hostkeys;
/// encrypting and decrypting packets
pub mod packet;
/// the server's side of the handshake
pub mod server;
