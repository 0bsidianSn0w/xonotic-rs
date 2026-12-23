// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Blub\0, David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/console.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The console (engine/console.c): storing printed text, converting it for the terminal and the log file, laying it
//! out on the screen, tab completion. The C keeps the cvars, commands, the mutex, files, network packets and the calls
//! that draw, and hands over what is needed in small records.
//!
//! Printing and drawing run under con_mutex, which the C holds around every call that touches the statics here. The
//! mutex is recursive and so is printing: a callback (a sound that can't be loaded, a font, a log file) may print again
//! in the middle of a line. So the state is only touched through raw pointers, and read again after every callback, which
//! gives the C's result in those cases too.
//!
//! Exact, with the C's quirks. Where the C reads or writes outside its buffers, this stops at their end; noted there.

/// the ring buffer of lines
pub mod buffer;
/// putting a completion into the edited line
pub mod complete;
/// the notify and chat areas and the text of the open console
pub mod draw;
/// the line being typed
pub mod input;
/// what the `maps` command finds out about a map file
pub mod maps;
/// completion of player names
pub mod nicks;
/// from printed text to complete lines
pub mod print;
/// graphical font characters to ASCII, color codes removed
pub mod sanitize;
/// color codes to terminal escapes
pub mod terminal;
/// word wrapping, remembered from frame to frame
pub mod wrap;

const CON_MASK_HIDENOTIFY: u32 = 128;
const CON_MASK_CHAT: u32 = 1;
const CON_MASK_INPUT: u32 = 2;
const CON_MASK_DEVELOPER: u32 = 4;

/// the three hex digits of a ^xRGB code at the start of `s` (after the x)
#[inline]
fn hex3(s: &[u8]) -> bool {
    s.len() >= 3 && s[..3].iter().all(u8::is_ascii_hexdigit)
}
