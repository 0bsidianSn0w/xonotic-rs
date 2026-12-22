// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/com_msg.c, engine/com_crc16.c and engine/common.c (SZ_*, COM_ParseToken_*) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Network messages and text tokens (replaces engine/com_msg.c's composite readers and writers, com_crc16.c, and
//! the COM_ParseToken_* functions of common.c). Exact in both directions: the bytes written, the values read, and
//! the buffer state left behind (cursize, readcount, badread, overflowed) are the C's, so the protocol is unchanged.
//!
//! The one-value functions (Buff*, Store*, SZ_Clear, SZ_GetSpace, SZ_Write, MSG_WriteByte, MSG_ReadLittleShort,
//! MSG_ReadCoord13i and so on) stay C in the engine: gcc inlines them into the entity and model loaders, where a
//! call into this library would cost more than the work. `read` and `write` have their own copies of those steps.

/// sizebuf_t: taking bytes out and getting space, with the C's bounds rules
pub mod buffer;
/// CRC-16 (hash tables, file checks, QuakeWorld packets)
pub mod crc;
/// MSG_Read* functions made of several values
pub mod read;
/// COM_ParseToken_*
pub mod token;
/// MSG_Write* functions made of several values
pub mod write;

use core::ffi::c_uint;

/// protocolversion_t of engine/common.h. The engine's enum is ordered so that the encodings are ranges
/// (com_msg.c checks the values used here).
pub type Protocol = c_uint;
pub const PROTOCOL_DARKPLACES4: Protocol = 5;
pub const PROTOCOL_DARKPLACES2: Protocol = 7;
pub const PROTOCOL_DARKPLACES1: Protocol = 8;
pub const PROTOCOL_QUAKEDP: Protocol = 9;
pub const PROTOCOL_NEHAHRABJP3: Protocol = 15;

/// how a protocol sends a coordinate
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Coord {
    /// 16 bits, 13.3 fixed point
    I13,
    /// 16 bits, whole units
    I16,
    F32,
}

#[inline]
pub(crate) fn coord_of(protocol: Protocol) -> Coord {
    match protocol {
        PROTOCOL_QUAKEDP..=PROTOCOL_NEHAHRABJP3 => Coord::I13,
        PROTOCOL_DARKPLACES4..=PROTOCOL_DARKPLACES2 => Coord::I16,
        _ => Coord::F32, // PROTOCOL_DARKPLACES1, and everything from PROTOCOL_DARKPLACES5 on
    }
}

/// true: angles are one byte, false: two
#[inline]
pub(crate) fn angle_is_byte(protocol: Protocol) -> bool {
    matches!(protocol, PROTOCOL_DARKPLACES4..=PROTOCOL_NEHAHRABJP3)
}
