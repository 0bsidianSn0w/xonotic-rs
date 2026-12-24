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

//! Key_Event: who gets a key that is pressed or released - the console, the menu, the chat line, CSQC, a video, or its
//! binding. A key's release goes to where its press went, even if the console or the menu opened in between.

use super::bindings::active;
use super::engine::*;
use super::names::{ESCAPE, F1, F12, SHIFT};
use super::{input, MAX_KEYS};
use crate::cmdcvar::types::CmdState;
use crate::sys::gamemode_e;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int, c_uint, CStr};
use core::mem::MaybeUninit;
use core::ptr::{addr_of, copy_nonoverlapping};

// keydest_t
pub const GAME: c_uint = 0;
const MESSAGE: c_uint = 1;
const MENU: c_uint = 2;
/// the menu waits for a key to bind
const MENU_GRABBED: c_uint = 3;
const CONSOLE: c_uint = 4;
const VOID: c_uint = 5;

// key_consoleactive bits: opened by the user, open because there is nothing else to show
const CONSOLE_USER: c_int = 1;
const CONSOLE_FORCED: c_int = 4;

/// 0 up, 1 down, 2 repeating
#[doc(hidden)]
pub static mut DOWN: [u8; MAX_KEYS] = [0; MAX_KEYS];
/// what a key typed when it was pressed; one byte, so repeats and the release of other characters get the low byte only
static mut ASCII: [i8; MAX_KEYS] = [0; MAX_KEYS];
/// where the press went
static mut DEST: [c_uint; MAX_KEYS] = [GAME; MAX_KEYS];

#[derive(Clone, Copy)]
struct Event {
    key: c_int,
    ascii: c_int,
    down: bool,
}
const WAITING: usize = 32;
static mut BLOCKED: bool = false;
/// events that came while they were blocked; more are lost
static mut QUEUE: [Event; WAITING] = [Event { key: 0, ascii: 0, down: false }; WAITING];
static mut QUEUED: usize = 0;

/// `key` is a key number
#[inline]
pub(super) unsafe fn is_down(key: c_int) -> bool {
    DOWN[key as usize] != 0
}

/// Key_EventQueue_Block: events wait from now on
///
/// # Safety
/// On the main thread, like all here.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_events_block() {
    BLOCKED = true;
}

/// Key_EventQueue_Unblock: handles what waited
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_events_unblock() {
    BLOCKED = false;
    let mut i = 0;
    while i < QUEUED {
        let e = QUEUE[i];
        xrs_key_event(e.key, e.ascii, e.down);
        i += 1;
    }
    QUEUED = 0;
}

/// Key_ReleaseAll
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_release_all() {
    QUEUED = 0;
    const STEP: usize = 64;
    const _: () = assert!(MAX_KEYS % STEP == 0);
    for base in (0..MAX_KEYS).step_by(STEP) {
        let keys = &*(addr_of!(DOWN) as *const u8).add(base).cast::<[u8; STEP]>();
        if keys.iter().fold(0, |a, b| a | b) == 0 {
            continue;
        }
        for key in base..base + STEP {
            if DOWN[key] != 0 {
                xrs_key_event(key as c_int, 0, false);
            }
        }
    }
}

/// Gives `f` a button command with the key as its argument: "+attack 512", or "-attack 512" with `sign`
unsafe fn with_key(sign: &CStr, command: *const c_char, key: c_int, f: impl FnOnce(*const c_char)) {
    const SIZE: usize = 1024;
    let mut buf = MaybeUninit::<[c_char; SIZE]>::uninit();
    let buf = buf.as_mut_ptr() as *mut c_char;
    let text = bytes(command);
    // sign, command, space, five digits, line end and terminator
    if text.len() + 9 > SIZE {
        // gets cut, and the terminal told
        dpsnprintf(buf, SIZE, c"%s%s %i\n".as_ptr(), sign.as_ptr(), command, key);
        return f(buf);
    }
    let to = buf as *mut u8;
    let mut n = 0;
    let mut put = |s: &[u8]| {
        copy_nonoverlapping(s.as_ptr(), to.add(n), s.len());
        n += s.len();
    };
    put(sign.to_bytes());
    put(text);
    put(b" ");
    let mut digits = [0u8; 5]; // MAX_KEYS has five
    let (mut i, mut left) = (digits.len(), key);
    loop {
        i -= 1;
        digits[i] = b'0' + (left % 10) as u8;
        left /= 10;
        if left == 0 {
            break;
        }
    }
    put(&digits[i..]);
    put(b"\n\0");
    f(buf);
}

/// Runs what a key is bound to when it is pressed (not when it repeats). A button command like +attack gets the key as
/// an argument, and its -attack when the key is released.
unsafe fn run(cmd: *mut CmdState, bind: *const c_char, key: c_int, down: bool) {
    let button = *bind as u8 == b'+';
    let state = DOWN[key as usize];
    if down && state == 1 {
        // in front of what waits: `wait` commands of others shall not delay it
        if button {
            with_key(c"", bind, key, |s| Cbuf_InsertText(cmd, s));
        } else {
            Cbuf_InsertText(cmd, bind);
        }
    } else if button && !down && state == 0 {
        // at the end, so that it comes after the press if both happen in one frame
        with_key(c"-", bind.add(1), key, |s| Cbuf_AddText(cmd, s));
    }
}

/// whether a binding opens and closes the console
unsafe fn toggles_console(bind: *const c_char) -> bool {
    !bind.is_null() && bytes(bind).starts_with(b"toggleconsole")
}

/// Escape and Shift+Escape work without a binding, so that nobody gets stuck
unsafe fn escape(cmd: *mut CmdState, dest: c_uint, ascii: c_int, down: bool) {
    let key = ESCAPE;
    if DOWN[key as usize] > 1 {
        return;
    }
    if is_down(SHIFT) {
        if down {
            Con_ToggleConsole_f(cmd_local);
            DEST[key as usize] = VOID; // the release is for nobody
        }
        return;
    }
    match dest {
        CONSOLE => {
            if down {
                if key_consoleactive & CONSOLE_FORCED != 0 {
                    key_consoleactive &= !CONSOLE_USER;
                    xrs_keys_menu_toggle();
                } else {
                    Con_ToggleConsole_f(cmd_local);
                }
            }
        }
        MESSAGE => {
            if down {
                input::message(cmd, key, ascii); // closes it
            }
        }
        MENU | MENU_GRABBED => xrs_keys_menu_event(key, ascii, down),
        GAME => {
            if !CL_VM_InputEvent(!down as c_int, key as f32, ascii as f32) && down {
                xrs_keys_menu_toggle();
            }
        }
        _ => Con_Printf(c"Key_Event: Bad key_dest\n".as_ptr()),
    }
}

/// Key_Event: a key was pressed (`down`, also when it repeats) or released. `ascii` is the character it types, if any.
///
/// # Safety
/// On the main thread, between frames.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_event(key: c_int, mut ascii: c_int, down: bool) {
    let cmd = cmd_local;
    let mut dest = key_dest;
    if !(0..MAX_KEYS as c_int).contains(&key) {
        return;
    }
    let k = key as usize;
    if BLOCKED {
        if QUEUED < WAITING {
            QUEUE[QUEUED] = Event { key, ascii, down };
            QUEUED += 1;
        }
        return;
    }

    let bound = active(key);
    let bind = *bound as *const c_char;
    if developer_insane.integer != 0 {
        let state = if down { c"down" } else { c"up" };
        Con_DPrintf(c"Key_Event(%i, '%c', %s) keydown %i bind \"%s\"\n".as_ptr(), key, if ascii != 0 { ascii } else { b'?' as c_int }, state.as_ptr(), DOWN[k] as c_int, if bind.is_null() { c"".as_ptr() } else { bind });
    }

    if key_consoleactive != 0 {
        dest = CONSOLE;
    }
    if down {
        DOWN[k] = (DOWN[k] + 1).min(2);
    } else {
        DOWN[k] = 0;
    }
    if down && DOWN[k] == 1 {
        ASCII[k] = ascii as i8;
        DEST[k] = dest;
    } else {
        ascii = ASCII[k] as c_int;
        dest = DEST[k];
    }

    if dest == VOID {
        return;
    }
    if key == ESCAPE {
        return escape(cmd, dest, ascii, down);
    }

    // function keys run their binding everywhere, except where the menu waits for a key to bind
    let omnicide = gamemode == gamemode_e::GAME_BLOODOMNICIDE as c_uint;
    if dest != MENU_GRABBED && (F1..=F12).contains(&key) && !omnicide {
        if !bind.is_null() {
            run(cmd, bind, key, down);
        }
        return;
    }

    if dest == CONSOLE {
        if !down {
            return;
        }
        // The key that opened the console closes it, unless it could be part of the text: with 1 only at the start of
        // the line, and the color code character (on German keyboards) only with 3 elsewhere
        let mode = con_closeontoggleconsole.integer;
        let anywhere = if ascii != b'^' as c_int { 2 } else { 3 };
        if mode != 0 && toggles_console(bind) && key_consoleactive & CONSOLE_USER != 0 && (mode >= anywhere || key_linepos == 1) {
            return Con_ToggleConsole_f(cmd_local);
        }
        if Sys_CheckParm(c"-noconsole".as_ptr()) != 0 {
            return;
        }
        return input::console(cmd, key, ascii);
    }

    if dest == MENU && down && con_closeontoggleconsole.integer != 0 && toggles_console(bind) && ascii != b'^' as c_int {
        // runs later, so the console doesn't get the text that this key types
        Cbuf_InsertText(cmd, c"toggleconsole\n".as_ptr());
        DEST[k] = VOID; // the release is for nobody
        return;
    }

    if cl_videoplaying != 0 {
        if omnicide {
            xrs_keys_menu_event(key, ascii, down);
        } else {
            CL_Video_KeyEvent(key, ascii, DOWN[k] != 0);
        }
        return;
    }

    match dest {
        MESSAGE => {
            if down {
                input::message(cmd, key, ascii);
            }
        }
        MENU | MENU_GRABBED => xrs_keys_menu_event(key, ascii, down),
        GAME => {
            // CSQC can take the key. It may also have bound it again, which frees the old text.
            if !CL_VM_InputEvent(!down as c_int, key as f32, ascii as f32) && !bind.is_null() && !(*bound).is_null() {
                run(cmd, *bound, key, down);
            }
        }
        _ => Con_Printf(c"Key_Event: Bad key_dest\n".as_ptr()),
    }
}
