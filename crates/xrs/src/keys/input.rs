// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Blub\0, terencehill, David Knapp (Cloudwalk) and
// bones_was_here (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/keys.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What the keys do while typing: in the console (Key_Console) and in the chat line (Key_Message).

use super::edit::{self, Buffer};
use super::engine::*;
use super::names::*;
use super::{event, history as lines};
use crate::cmdcvar::types::CmdState;
use crate::utf8::enabled;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int};
use core::ptr::{addr_of, addr_of_mut};

// which of Ctrl, Shift and Alt are down
const NONE: u8 = 0;
const CTRL_: u8 = 1;
const SHIFT_: u8 = 2;
const ALT_: u8 = 4;

unsafe fn mods() -> u8 {
    let down = |key, bit| if event::is_down(key) { bit } else { 0 };
    down(CTRL, CTRL_) | down(SHIFT, SHIFT_) | down(ALT, ALT_)
}

/// CON_TEXTSIZE: scrolls to the top
const TOP: c_int = 1048576;

/// letters and digits as key numbers
const fn ch(c: u8) -> c_int {
    c as c_int
}
const U: c_int = ch(b'u');
const V: c_int = ch(b'v');
const H: c_int = ch(b'h');

/// length of a NUL-terminated text in a buffer
#[inline]
pub(super) fn len(s: &[u8]) -> usize {
    s.iter().position(|c| *c == 0).unwrap_or(s.len())
}

/// Key_ClearEditLine: empties a line and returns where its cursor goes
///
/// # Safety
/// On the main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_clear_line(is_console: bool) -> c_int {
    if is_console {
        key_line[0] = b']';
        key_line[1] = 0;
        1
    } else {
        chat_buffer[0] = 0;
        0
    }
}

/// Key_Convert_NumPadKey: what a keypad key types
fn keypad(key: c_int) -> c_int {
    ch(match key {
        KP_DIVIDE => b'/',
        KP_MINUS => b'-',
        KP_PLUS => b'+',
        KP_0..=KP_9 => b'0' + (key - KP_0) as u8,
        KP_PERIOD => b'.',
        _ => return key,
    })
}

/// Pastes the clipboard. Without one nothing happens.
unsafe fn paste(line: *mut Buffer, pos: usize) -> usize {
    let text = Sys_SDL_GetClipboardData();
    if text.is_null() {
        return pos;
    }
    let pos = edit::paste(&mut *line, pos, bytes(text));
    xrs_keys_free(text);
    pos
}

/// Ctrl+Tab: puts the value of the cvar at the cursor behind its name
unsafe fn append_value(line: *mut Buffer, pos: usize) -> usize {
    let (start, end) = edit::word_at(&*line, pos);
    if start == end {
        return start;
    }
    // the name, terminated in place while it is looked up
    let behind = (*line)[end];
    (*line)[end] = 0;
    let value = xrs_keys_cvar_string((line as *const c_char).add(start));
    (*line)[end] = behind;
    let value = bytes(value);
    if value.is_empty() {
        return end;
    }
    edit::insert_value(&mut *line, end, value).unwrap_or_else(|| {
        Con_Printf(c"Couldn't append cvar value, edit line too long.\n".as_ptr());
        end
    })
}

/// Key_Parse_CommonKeys: the keys that do the same in both lines. Returns the new cursor, or None if it isn't such a
/// key. (The keypad's keys come as what they type, so they don't move the cursor.)
unsafe fn common(cmd: *mut CmdState, is_console: bool, key: c_int, mods: u8) -> Option<c_int> {
    let (line, pos, start) = if is_console { (addr_of_mut!(key_line), key_linepos, 1) } else { (addr_of_mut!(chat_buffer), chat_bufferpos, 0) };
    let pos = pos.max(0) as usize;
    let new = match (key, mods) {
        (V, CTRL_) | (INS, SHIFT_) => paste(line, pos),
        (U, CTRL_) => return Some(xrs_key_clear_line(is_console)),
        (TAB, CTRL_) if is_console => append_value(line, pos),
        (TAB, NONE) => return Some(Con_CompleteCommandLine(cmd, is_console)).filter(|p| *p >= 0),
        (LEFTARROW, CTRL_) => edit::left_word(&*line, start, pos),
        (LEFTARROW, SHIFT_) => edit::left_visible(&*line, start, pos),
        (LEFTARROW, NONE) => edit::left(&*line, start, pos),
        (BACKSPACE, NONE) | (H, CTRL_) => edit::delete_before(&mut *line, start, pos),
        (DEL, NONE) => {
            edit::delete_at(&mut *line, pos);
            pos
        }
        (RIGHTARROW, CTRL_) => edit::right_word(&*line, pos),
        (RIGHTARROW, SHIFT_) => edit::right_visible(&*line, pos),
        (RIGHTARROW, NONE) => edit::right(&*line, pos),
        (INS, NONE) => {
            key_insert = !key_insert;
            pos
        }
        (HOME, CTRL_) if is_console => {
            con_backscroll = TOP;
            pos
        }
        (HOME, NONE) => start,
        (END, CTRL_) if is_console => {
            con_backscroll = 0;
            pos
        }
        (END, NONE) => len(&*line),
        _ => return None,
    };
    Some(new as c_int)
}

/// how many lines a part of the console's height holds: 1 half of the screen, 2 a quarter
unsafe fn page(shift: c_int) -> c_int {
    let size = con_textsize.integer;
    (vid_conheight.integer >> shift).wrapping_div(if size == 0 { 1 } else { size })
}

unsafe fn scroll(lines: c_int) {
    con_backscroll = con_backscroll.wrapping_add(lines);
}

/// Key_Console: a key pressed while the console is open
///
/// # Safety
/// On the main thread, `cmd` is the engine's local interpreter.
pub(super) unsafe fn console(cmd: *mut CmdState, key: c_int, unicode: c_int) {
    let key = keypad(key);
    let mods = mods();
    // Ctrl+Alt types characters: Windows sends it for AltGr
    if mods & (CTRL_ | ALT_) != CTRL_ | ALT_ {
        if let Some(pos) = common(cmd, true, key, mods) {
            key_linepos = pos;
            return;
        }
        if console_key(cmd, key, mods) {
            return;
        }
    }
    if unicode >= 32 {
        key_linepos = add_char(addr_of_mut!(key_line), key_linepos, unicode);
    }
}

unsafe fn add_char(line: *mut Buffer, pos: c_int, unicode: c_int) -> c_int {
    edit::add_char(&mut *line, pos.max(0) as usize, unicode, key_insert) as c_int
}

/// the keys that only the console has; false if it isn't one
unsafe fn console_key(cmd: *mut CmdState, key: c_int, mods: u8) -> bool {
    const L: c_int = ch(b'l');
    const Q: c_int = ch(b'q');
    const P: c_int = ch(b'p');
    const N: c_int = ch(b'n');
    const F: c_int = ch(b'f');
    const R: c_int = ch(b'r');
    const COMMA: c_int = ch(b',');
    const PERIOD: c_int = ch(b'.');
    const PLUS: c_int = ch(b'+');
    const EQUALS: c_int = ch(b'=');
    const MINUS: c_int = ch(b'-');
    const ZERO: c_int = ch(b'0');
    const CTRL_SHIFT: u8 = CTRL_ | SHIFT_;
    match (key, mods) {
        (ENTER | KP_ENTER, NONE) => {
            // in front of what waits, so that a loop like `alias foo "bar; wait; foo"; foo` can be broken
            Cbuf_InsertText(cmd, (addr_of!(key_line) as *const c_char).add(1));
            lines::push();
            key_linepos = xrs_key_clear_line(true);
            xrs_keys_show_command();
        }
        (L, CTRL_) => Cbuf_AddText(cmd, c"clear\n".as_ptr()),
        // like zsh: keep the line for later
        (Q, CTRL_) => {
            lines::push();
            key_linepos = xrs_key_clear_line(true);
        }
        (UPARROW, NONE) | (P, CTRL_) => lines::up(),
        (DOWNARROW, NONE) | (N, CTRL_) => lines::down(),
        (F, CTRL_) => lines::find_all(),
        (R, CTRL_SHIFT) => lines::find_forwards(),
        (R, CTRL_) => lines::find_backwards(),
        (COMMA, CTRL_) => lines::first(),
        (PERIOD, CTRL_) => lines::last(),
        (PGUP, CTRL_) | (MWHEELUP, SHIFT_) => scroll(page(2).wrapping_sub(1)),
        (PGUP, NONE) => scroll(page(1).wrapping_sub(3)),
        (PGDN, CTRL_) | (MWHEELDOWN, SHIFT_) => scroll(page(2).wrapping_sub(1).wrapping_neg()),
        (PGDN, NONE) => scroll(page(1).wrapping_sub(3).wrapping_neg()),
        (MWHEELUP, CTRL_) => scroll(1),
        (MWHEELUP, NONE) => scroll(5),
        (MWHEELDOWN, CTRL_) => scroll(-1),
        (MWHEELDOWN, NONE) => scroll(-5),
        // text size
        (EQUALS | PLUS, CTRL_) => {
            if con_textsize.integer < 128 {
                Cvar_SetValueQuick(addr_of_mut!(con_textsize), (con_textsize.integer + 1) as f32);
            }
        }
        (MINUS, CTRL_) => {
            if con_textsize.integer > 1 {
                Cvar_SetValueQuick(addr_of_mut!(con_textsize), (con_textsize.integer - 1) as f32);
            }
        }
        (ZERO, CTRL_) => xrs_keys_reset_textsize(),
        _ => return false,
    }
    true
}

/// Key_Message: a key pressed while typing a chat message or a command (messagemode, commandmode)
///
/// # Safety
/// On the main thread, `cmd` is the engine's local interpreter.
pub(super) unsafe fn message(cmd: *mut CmdState, key: c_int, ascii: c_int) {
    let key = keypad(key);
    let done = matches!(key, ENTER | KP_ENTER) || ascii == 10 || ascii == 13;
    if done {
        let text = addr_of!(chat_buffer);
        if chat_mode < 0 {
            // not Cbuf_AddText, so that arguments can have semicolons; but this has no variables
            const SRC_LOCAL: u32 = 1;
            Cmd_ExecuteString(cmd, text as *const c_char, len(&*text), SRC_LOCAL, true);
        } else {
            let mut buf = [0 as c_char; 1024];
            dpsnprintf(buf.as_mut_ptr(), buf.len(), c"%s %s".as_ptr(), if chat_mode != 0 { c"say_team".as_ptr() } else { c"say ".as_ptr() }, text);
            CL_ForwardToServer(buf.as_ptr());
        }
    }
    if done || key == ESCAPE {
        key_dest = event::GAME;
        chat_bufferpos = xrs_key_clear_line(false);
        return;
    }
    let mods = mods();
    if let Some(pos) = common(cmd, false, key, mods) {
        chat_bufferpos = pos;
        return;
    }
    // Ctrl with a key gives a number below 32 and shows a character of the charmap
    let unicode = if ascii > 0 && ascii < 32 && enabled() { 0xe000 + ascii } else { ascii };
    if unicode != 0 {
        chat_bufferpos = add_char(addr_of_mut!(chat_buffer), chat_bufferpos, unicode);
    }
}
