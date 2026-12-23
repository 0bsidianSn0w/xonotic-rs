// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_parse.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The C's globals and the message reader.

use super::engine::{Con_Printf, Host_Error, InfoString_GetValue};
use crate::msg::buffer::take;
use crate::msg::read::{xrs_msg_read_angle, xrs_msg_read_coord, xrs_msg_read_string, xrs_msg_read_vector};
use crate::netchan::channel::NetConn;
use crate::sys::{client_state_t, cvar_t, entity_state_t, scoreboard_t, sizebuf_t};
use core::ffi::{c_char, c_int, c_uint, c_void, CStr};
use core::mem::MaybeUninit;

/// protocolversion_t (cl_parse.c asserts the values)
pub const DP8: c_uint = 1;
pub const DP7: c_uint = 2;
pub const DP5: c_uint = 4;
pub const DP4: c_uint = 5;
pub const DP3: c_uint = 6;
pub const DP2: c_uint = 7;
pub const DP1: c_uint = 8;
pub const QUAKEDP: c_uint = 9;
pub const NEHAHRAMOVIE: c_uint = 10;
pub const QUAKE: c_uint = 11;
pub const QUAKEWORLD: c_uint = 12;
pub const BJP: c_uint = 13;
pub const BJP2: c_uint = 14;
pub const BJP3: c_uint = 15;

/// Quake's protocol and those that only widen parts of it
pub fn is_quake(protocol: c_uint) -> bool {
    matches!(protocol, QUAKEDP | NEHAHRAMOVIE | QUAKE | BJP | BJP2 | BJP3)
}

pub const SIGNONS: c_int = 4;
pub const MAX_QPATH: usize = 128;
pub const MAX_INPUTLINE: usize = 16384;
pub const MAX_EDICTS: c_int = 32768;
pub const MAX_MODELS: c_int = 8192;
pub const MAX_SOUNDS: c_int = 4096;
pub const MAX_CL_STATS: c_int = 256;
/// clc_stringcmd and qw_clc_stringcmd
pub const STRINGCMD: c_int = 4;

/// The part of client_static_t about the file being downloaded (qw_downloadname and on; cl_parse.c asserts the layout)
#[repr(C)]
pub struct Download {
    pub name: [c_char; MAX_QPATH],
    pub memory: *mut u8,
    pub cursize: c_int,
    pub maxsize: c_int,
    pub number: c_int,
    pub percent: c_int,
    /// qw_downloadtype_t
    pub kind: c_uint,
    speedtime: f64,
    pub speedcount: c_int,
    speedrate: c_int,
    pub deflate: bool,
}

/// cl_downloadack_t
#[repr(C)]
pub struct DownloadAck {
    pub start: c_int,
    pub size: c_int,
}

/// xrs_clenv_t of cl_parse.c: where the C keeps things. Nothing here is ever null, but what they point to changes in
/// most calls into the engine, so it is always read again.
#[repr(C)]
pub struct Env {
    pub cl: *mut client_state_t,
    pub message: *mut sizebuf_t,
    /// cl_readstring, MAX_INPUTLINE bytes: the text last read
    pub text: *mut c_char,
    pub realtime: *const f64,
    pub defaultstate: *const entity_state_t,
    /// palette_rgb
    pub palette: *const [[u8; 3]; 256],
    pub parsingerror: *mut c_int,
    pub vid_activewindow: *const bool,
    pub gamemode: *const c_int,
    // client_static_t
    pub protocol: *mut c_uint,
    pub signon: *const c_int,
    pub netcon: *const *mut NetConn,
    pub servermovesequence: *mut c_uint,
    pub demonum: *const c_int,
    pub forcetrack: *const c_int,
    pub demoplayback: *const bool,
    pub demorecording: *const bool,
    pub timedemo: *const bool,
    pub acks: *mut [DownloadAck; 4],
    pub download: *mut Download,
    pub csprogsdata: *mut *mut u8,
    pub csprogsdatasize: *mut i64,
    // cvars
    pub cl_shownet: *const cvar_t,
    pub cl_lerpexcess: *const cvar_t,
    pub cl_nettimesyncfactor: *const cvar_t,
    pub cl_nettimesyncboundmode: *mut cvar_t,
    pub cl_nettimesyncboundtolerance: *const cvar_t,
    pub cl_sound_ric_gunshot: *const cvar_t,
    pub csqc_progname: *const cvar_t,
    pub developer_extra: *const cvar_t,
    pub snd_cdautopause: *const cvar_t,
    pub snd_initialized: *const cvar_t,
    pub bgmvolume: *const cvar_t,
    pub rand_max: c_int,
}

/// Every method needs what the C guarantees: the pointers are valid and cl_message is a valid buffer.
#[allow(clippy::missing_safety_doc)]
impl Env {
    #[inline(always)]
    pub unsafe fn protocol(&self) -> c_uint {
        *self.protocol
    }

    // One-value readers: -1 (and badread) at the end of the message, as the MSG_Read* macros.

    #[inline(always)]
    unsafe fn next<const N: usize>(&self) -> Option<[u8; N]> {
        take(&mut *self.message)
    }
    #[inline(always)]
    pub unsafe fn byte(&self) -> c_int {
        self.next().map_or(-1, |[b]: [u8; 1]| b as c_int)
    }
    #[inline(always)]
    pub unsafe fn char(&self) -> c_int {
        self.next().map_or(-1, |[b]: [u8; 1]| b as i8 as c_int)
    }
    #[inline(always)]
    pub unsafe fn short(&self) -> c_int {
        self.next().map_or(-1, i16::from_le_bytes) as c_int
    }
    /// (unsigned short) MSG_ReadShort: 65535 at the end
    #[inline(always)]
    pub unsafe fn ushort(&self) -> c_int {
        self.short() & 0xffff
    }
    #[inline(always)]
    pub unsafe fn long(&self) -> c_int {
        self.next().map_or(-1, i32::from_le_bytes)
    }
    #[inline(always)]
    pub unsafe fn float(&self) -> f32 {
        self.next().map_or(-1.0, f32::from_le_bytes)
    }
    #[inline]
    pub unsafe fn angle16(&self) -> f32 {
        (self.short() as f64 * (360.0 / 65536.0)) as f32
    }
    #[inline]
    pub unsafe fn angle(&self) -> f32 {
        xrs_msg_read_angle(self.message, self.protocol())
    }
    #[inline]
    pub unsafe fn coord(&self) -> f32 {
        xrs_msg_read_coord(self.message, self.protocol())
    }
    #[inline]
    pub unsafe fn vector(&self) -> [f32; 3] {
        let mut v = [0.0; 3];
        xrs_msg_read_vector(self.message, v.as_mut_ptr(), self.protocol());
        v
    }

    /// Reads a string into `text`. The result is what is in `text` now: it changes with the next string.
    #[inline]
    pub unsafe fn string<'a>(&self) -> &'a [u8] {
        let len = xrs_msg_read_string(self.message, self.text, MAX_INPUTLINE);
        core::slice::from_raw_parts(self.text as *const u8, len)
    }

    /// The score of a client number that was checked
    #[inline]
    pub unsafe fn score(&self, i: c_int) -> *mut scoreboard_t {
        debug_assert!(i >= 0 && i < (*self.cl).maxclients);
        (*self.cl).scores.add(i as usize)
    }

    /// The client number that starts most scoreboard commands
    pub unsafe fn client(&self, command: &CStr) -> *mut scoreboard_t {
        let i = self.byte();
        if i < 0 || i >= (*self.cl).maxclients {
            Host_Error(c"CL_ParseServerMessage: invalid client index %i in %s".as_ptr(), i, command.as_ptr());
        }
        self.score(i)
    }
}

/// a char array of the C as bytes
///
/// # Safety
/// `p` is valid and nothing else uses the array while the slice lives.
#[inline]
pub unsafe fn bytes<'a, const N: usize>(p: *mut [c_char; N]) -> &'a mut [u8] {
    core::slice::from_raw_parts_mut(p as *mut u8, N)
}

/// The text in a char array, up to its NUL
///
/// # Safety
/// `p` is valid; the array doesn't change while the slice lives.
#[inline]
pub unsafe fn text_of<'a, const N: usize>(p: *const [c_char; N]) -> &'a [u8] {
    crate::netchan::text::until_nul(core::slice::from_raw_parts(p as *const u8, N))
}

/// dp_strlcpy: cuts what doesn't fit, with the warning. Bytes behind the terminator stay. `src` holds no NUL.
///
/// # Safety
/// `dst` has room for `size` bytes (at least 1), and isn't part of `src`.
pub unsafe fn strlcpy(dst: *mut c_char, size: usize, src: &[u8], func: &CStr) -> usize {
    let len = src.len().min(size - 1);
    core::ptr::copy_nonoverlapping(src.as_ptr(), dst as *mut u8, len);
    *dst.add(len) = 0;
    if len < src.len() {
        Con_Printf(c"^3%s:%u: src string unterminated or truncated to %lu bytes: \"%s\"\n".as_ptr(), func.as_ptr(), line!(), len as core::ffi::c_ulong, dst);
    }
    len
}

/// atoi of the value of a key in an infostring; the value is cut to N - 1 bytes
///
/// # Safety
/// `info` is NUL-terminated.
pub unsafe fn info_int<const N: usize>(info: *const c_char, key: &CStr) -> c_int {
    let mut value = MaybeUninit::<[c_char; N]>::uninit();
    let value = value.as_mut_ptr() as *mut c_char;
    InfoString_GetValue(info, key.as_ptr(), value, N);
    crate::netchan::text::atoi(crate::netchan::text::cstr(value))
}

/// bound() of mathlib.h (NaN gives the minimum)
#[inline(always)]
pub fn bound<T: PartialOrd>(min: T, n: T, max: T) -> T {
    if n >= min {
        if n < max { n } else { max }
    } else {
        min
    }
}

/// CRC_Block
///
/// # Safety
/// `data` holds `size` bytes.
pub unsafe fn crc(data: *const u8, size: c_int) -> c_int {
    crate::msg::crc::xrs_crc_block(data, size as usize) as c_int
}

/// a null of any type, for the engine's optional arguments
pub const NULL: *mut c_void = core::ptr::null_mut();
