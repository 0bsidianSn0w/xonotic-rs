// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_parse.c and engine/cl_demo.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Parsing what the server sends (replaces the parsing half of engine/cl_parse.c, and the demo files of cl_demo.c).
//! For every valid message the state it leaves, the text it prints, the replies to the server and the order of the
//! calls into the engine are the C's.
//!
//! This is the client's most exposed code: every byte of a message comes from a server that may be hostile. Indices,
//! counts and lengths are checked before use, and a value that made the C read or write out of bounds ends the
//! connection with Host_Error, as other corrupt messages do. The places are marked "the C" in the code below;
//! difftest/clparse.rs has them as a list, since the reference needs the same checks to be testable.
//!
//! Loading models and sounds, sending the player's settings and saving files stay in cl_parse.c, called from here
//! where the C did. Host_Error leaves by longjmp, also from inside most of those calls, so nothing here may own
//! anything that has to be dropped.

/// svc_clientdata, QuakeWorld's nails, and the pickup times
pub mod clientdata;
/// demo files and the timedemo statistics
pub mod demo;
/// file downloads, for both protocol families
pub mod download;
/// the loop over the commands of a message
pub mod dispatch;
/// engine functions called from here
pub(crate) mod engine;
/// what the C hands over: its globals, and a reader for the message
pub mod env;
/// the server's clock and cl.time
pub mod nettime;
/// what one command of a NetQuake style message does
pub mod nq;
/// ping and status replies in the text the server prints
pub mod print;
/// what one command of a QuakeWorld message does
pub mod qw;
/// QuakeWorld's lists of models and sounds, and what is asked from the server for them
pub mod qwlists;
/// svc_serverinfo
pub mod serverinfo;
/// sounds, static entities, baselines and effects
pub mod spawn;
/// svc_temp_entity
pub mod tempent;
