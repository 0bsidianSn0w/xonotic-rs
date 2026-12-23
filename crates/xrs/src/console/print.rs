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

//! Con_MaskPrint and Con_PrintToHistory: printed text is collected until a line is complete, which then goes to the log,
//! to the history that the console draws, and to the terminal.

use super::buffer::{xrs_conbuffer_addline, xrs_conbuffer_deletelastline, ConBuffer};
use super::{terminal, CON_MASK_CHAT, CON_MASK_DEVELOPER};
use crate::vmstr::{bytes, find_either};
use core::ffi::{c_char, c_int};
use core::ptr::{addr_of, addr_of_mut, copy_nonoverlapping};

/// MAX_INPUTLINE; a line is printed when half of this is full
pub const LINE: usize = 16384;
/// CON_TEXTSIZE of a normal build
const HISTORY: usize = 1048576;

/// xrs_conprint_t of console.c: what decides where a line goes and how
#[repr(C)]
pub struct PrintEnv {
    /// null: the lines aren't kept
    pub history: *mut ConBuffer,
    /// string_colors, for the digits
    pub colors: *const [[f32; 4]; 10],
    /// cl.time
    pub time: f64,
    pub brightness: f32,
    pub contrast: f32,
    pub colortranslation: c_int,
    pub timestamps: bool,
    pub developer: bool,
    pub terminal: bool,
    pub special: bool,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<PrintEnv>() == 40);

extern "C" {
    /// whether characters go to an rcon client or a UDP log; if not, the packet being filled is dropped
    fn xrs_con_rcon_active() -> bool;
    fn xrs_con_rcon_addchar(c: c_int);
    /// the sound of a chat message whose text starts with `first`
    fn xrs_con_chatsound(first: c_int);
    fn xrs_con_timestring(buf: *mut c_char, size: usize) -> usize;
    fn xrs_con_log(line: *const c_char);
    fn xrs_con_sysprint(text: *const c_char, len: usize);
}

/// The line being collected. Under con_mutex; a callback may print and so change it.
struct State {
    mask: u32,
    index: usize,
    line: [u8; LINE],
    /// the line for the terminal. Printing to the terminal can't print again, so there is only one at a time.
    out: [u8; terminal::OUT],
    // Con_PrintToHistory's
    cr_pending: bool,
    bufpos: usize,
    buf: [u8; HISTORY],
}
static mut STATE: State = State { mask: 0, index: 0, line: [0; LINE], out: [0; terminal::OUT], cr_pending: false, bufpos: 0, buf: [0; HISTORY] };

/// appends to the line; the last byte stays free for the terminator (the C can write one past the end when a very long
/// timeformat has filled the line)
#[inline]
unsafe fn push(st: *mut State, c: u8) {
    if (*st).index < LINE - 1 {
        (*st).line[(*st).index] = c;
        (*st).index += 1;
    }
}

/// Con_MaskPrint, with con_mutex held
///
/// # Safety
/// `msg` is NUL-terminated, `env` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_con_maskprint(env: &PrintEnv, additional: u32, msg: *const c_char) {
    let st = addr_of_mut!(STATE);
    let msg = bytes(msg);
    let mut i = 0;
    while i < msg.len() {
        // nearly always inactive; only a callback can change that, and those come at the ends of a line
        let rcon = xrs_con_rcon_active();
        if rcon {
            xrs_con_rcon_addchar(msg[i] as c_char as c_int);
        }
        if (*st).index == 0 {
            // a new line: reset the color
            push(st, b'^');
            push(st, b'7');
            // the codes of chat messages must come first
            let kind = msg[i];
            if (1..=3).contains(&kind) {
                i += 1;
                let next = msg.get(i).map_or(0, |c| *c as c_char as c_int);
                if kind == 1 {
                    xrs_con_chatsound(next);
                }
                // 3 is a chat message without a sound
                if kind != 2 {
                    (*st).mask = CON_MASK_CHAT;
                }
                push(st, b'^');
                push(st, b'3');
                if rcon && next != 0 {
                    xrs_con_rcon_addchar(next);
                }
            }
            if env.timestamps && (*st).index < LINE {
                let n = xrs_con_timestring((addr_of_mut!((*st).line) as *mut c_char).add((*st).index), LINE - (*st).index);
                (*st).index = ((*st).index + n).min(LINE - 1);
            }
            (*st).mask |= additional;
        }
        // a message that ends after the chat code: the C appends the terminator and reads on behind it; here the next
        // message goes on with the line
        let Some(&c) = msg.get(i) else { return };
        push(st, c);
        i += 1;
        if c == b'\n' || (*st).index >= LINE / 2 {
            finish_line(st, env);
            continue;
        }
        if !rcon && i < msg.len() {
            // the rest of the line at once
            let rest = &msg[i..msg.len().min(i + LINE / 2 - (*st).index)];
            let n = find_either(rest, b'\n', b'\n').map_or(rest.len(), |k| k + 1);
            copy_nonoverlapping(rest.as_ptr(), (addr_of_mut!((*st).line) as *mut u8).add((*st).index), n);
            (*st).index += n;
            i += n;
            if rest[n - 1] == b'\n' || (*st).index >= LINE / 2 {
                finish_line(st, env);
            }
        }
    }
}

unsafe fn finish_line(st: *mut State, env: &PrintEnv) {
    let line = addr_of_mut!((*st).line) as *mut u8;
    *line.add((*st).index) = 0;
    xrs_con_log(line as *const c_char);
    if !env.history.is_null() {
        to_history(st, env, bytes(line as *const c_char));
    }
    if env.terminal && (env.developer || (*st).mask & CON_MASK_DEVELOPER == 0) {
        let mut len = bytes(line as *const c_char).len();
        if env.special {
            len = terminal::translate(line, len);
        }
        if env.colortranslation == -1 {
            // the length from before the translation, as the C
            xrs_con_sysprint(line as *const c_char, (*st).index);
        } else {
            let text = core::slice::from_raw_parts(line, len);
            let out = &mut *addr_of_mut!((*st).out);
            let n = if env.colortranslation > 0 { terminal::escapes(text, env, &*env.colors, out) } else { terminal::strip(text, out) };
            out[n.min(terminal::OUT - 1)] = 0;
            xrs_con_sysprint(addr_of!((*st).out) as *const c_char, n);
        }
    }
    (*st).index = 0;
    (*st).mask = 0;
}

/// Con_PrintToHistory: \n ends a line, \r ends one that the next character replaces
unsafe fn to_history(st: *mut State, env: &PrintEnv, mut text: &[u8]) {
    let con = env.history;
    if (*con).text.is_null() {
        return;
    }
    // a line is cut when it fills the buffer
    let max = (((*con).textsize - 1).max(1) as usize).min(HISTORY);
    let buf = addr_of_mut!((*st).buf) as *mut u8;
    let mask = (*st).mask;
    let add = |p: *const u8, len: usize| xrs_conbuffer_addline(con, p as *const c_char, len as c_int, mask, env.time);
    while !text.is_empty() {
        if (*st).cr_pending {
            xrs_conbuffer_deletelastline(con);
            (*st).cr_pending = false;
        }
        let end = find_either(text, b'\n', b'\r');
        let n = end.unwrap_or(text.len());
        let pos = (*st).bufpos;
        if pos + n >= max {
            let k = max.saturating_sub(pos);
            copy_nonoverlapping(text.as_ptr(), buf.add(pos), k);
            add(buf, max);
            (*st).bufpos = 0;
            text = &text[k..];
            continue;
        }
        let Some(end) = end else {
            copy_nonoverlapping(text.as_ptr(), buf.add(pos), n);
            (*st).bufpos = pos + n;
            return;
        };
        if pos == 0 {
            add(text.as_ptr(), n);
        } else {
            copy_nonoverlapping(text.as_ptr(), buf.add(pos), n);
            add(buf, pos + n);
            (*st).bufpos = 0;
        }
        (*st).cr_pending = text[end] == b'\r';
        text = &text[end + 1..];
    }
}

extern "C" {
    /// prints a line of `len` bytes at most, `spaces` to the right, hidden from the notify lines
    fn xrs_con_printindented(spaces: c_int, len: c_int, text: *const c_char);
}

/// Con_CenterPrintf after the formatting: prints the lines of `msg` (of `len` bytes) centered in `width` characters
///
/// # Safety
/// `msg` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_con_centerprint(msg: *const c_char, len: c_int, width: c_int) {
    let text = bytes(msg);
    let (mut pos, mut left) = (0, len);
    while pos < text.len() {
        let newline = find_either(&text[pos..], b'\n', b'\n');
        let line = newline.map_or(left, |n| n as c_int);
        let spaces = if line < width { (width.wrapping_sub(line) / 2).min(20) } else { 0 };
        xrs_con_printindented(spaces, line, msg.add(pos));
        let Some(n) = newline else { return };
        left -= n as c_int + 1;
        pos += n + 1;
    }
}
