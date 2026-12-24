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

//! Bindings: a command for each key, in eight maps of which two are active, one in front of the other.

use super::engine::*;
use super::names::xrs_key_to_string;
use super::{LINE, MAX_BINDMAPS, MAX_KEYS};
use crate::cmdcvar::expand::xrs_cmd_quote_string;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int, c_void};
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, null, null_mut};

/// the active bind map, and the one for keys that have no binding there
static mut ACTIVE: [c_int; 2] = [0; 2];

/// TINYSTR_LEN
const CHAR_SIZE: usize = 4;

/// Where the binding of a key is, or null. The maps lie behind each other: as in the C, a negative key number is one of
/// the map before.
#[inline]
pub(super) unsafe fn slot(key: c_int, map: c_int) -> *mut *mut c_char {
    if key >= MAX_KEYS as c_int || !(0..MAX_BINDMAPS as c_int).contains(&map) {
        return null_mut();
    }
    let i = map as isize * MAX_KEYS as isize + key as isize;
    if i < 0 {
        return null_mut();
    }
    (addr_of_mut!(keybindings) as *mut *mut c_char).offset(i)
}

/// where the binding that a key (0 <= key < MAX_KEYS) now has is; what is there can be null
#[inline]
pub(super) unsafe fn active(key: c_int) -> *mut *mut c_char {
    // the maps are always valid
    let maps = addr_of_mut!(keybindings) as *mut *mut c_char;
    let slot = |map: c_int| maps.add(map as usize * MAX_KEYS + key as usize);
    let first = slot(ACTIVE[0]);
    if (*first).is_null() {
        slot(ACTIVE[1])
    } else {
        first
    }
}

/// Key_SetBinding: binds a key, or removes its binding if the command is empty. False if there is no such key or map.
///
/// # Safety
/// `binding` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_set_binding(key: c_int, map: c_int, binding: *const c_char) -> bool {
    let to = slot(key, map);
    if key == -1 || to.is_null() {
        return false;
    }
    let old = *to;
    *to = null_mut();
    let text = bytes(binding);
    if !text.is_empty() {
        let new = xrs_keys_alloc(text.len() + 1);
        core::ptr::copy_nonoverlapping(binding, new, text.len() + 1);
        *to = new;
    }
    // last, as the new text may be part of it
    if !old.is_null() {
        xrs_keys_free(old);
    }
    true
}

/// Key_GetBindMap
///
/// # Safety
/// The pointers are null or writable.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_get_bindmap(fg: *mut c_int, bg: *mut c_int) {
    if !fg.is_null() {
        *fg = ACTIVE[0];
    }
    if !bg.is_null() {
        *bg = ACTIVE[1];
    }
}

/// Key_SetBindMap: a negative number leaves that map as it is
///
/// # Safety
/// On the main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_set_bindmap(fg: c_int, bg: c_int) -> bool {
    if fg >= MAX_BINDMAPS as c_int || bg >= MAX_BINDMAPS as c_int {
        return false;
    }
    if fg >= 0 {
        ACTIVE[0] = fg;
    }
    if bg >= 0 {
        ACTIVE[1] = bg;
    }
    true
}

/// Key_GetBind: the binding of a key in a map (negative: in the active ones), or null
///
/// # Safety
/// On the main thread; the text is gone when the key is bound again.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_get_bind(key: c_int, map: c_int) -> *const c_char {
    if !(0..MAX_KEYS as c_int).contains(&key) || map >= MAX_BINDMAPS as c_int {
        return null();
    }
    if map >= 0 {
        *slot(key, map)
    } else {
        *active(key)
    }
}

/// Key_FindKeysForCommand: the first `count` keys bound to exactly this command, the rest -1
///
/// # Safety
/// `command` is NUL-terminated, `keys` holds `count` numbers.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_find(command: *const c_char, keys: *mut c_int, count: c_int, map: c_int) {
    if count <= 0 {
        return;
    }
    let keys = core::slice::from_raw_parts_mut(keys, count as usize);
    keys.fill(-1);
    if map >= MAX_BINDMAPS as c_int {
        return;
    }
    let command = bytes(command);
    let row = |m: c_int| slot(0, m) as *const *const c_char;
    let (first, second) = if map >= 0 { (row(map), row(map)) } else { (row(ACTIVE[0]), row(ACTIVE[1])) };
    let mut found = 0;
    for key in 0..MAX_KEYS {
        let mut bind = *first.add(key);
        if bind.is_null() {
            bind = *second.add(key);
            if bind.is_null() {
                continue;
            }
        }
        if bytes(bind) == command {
            keys[found] = key as c_int;
            found += 1;
            if found == keys.len() {
                break;
            }
        }
    }
}

/// Key_Unbindall_f
///
/// # Safety
/// On the main thread.
pub unsafe fn unbind_all() {
    for map in 0..MAX_BINDMAPS as c_int {
        for key in 0..MAX_KEYS as c_int {
            if !(*slot(key, map)).is_null() {
                xrs_key_set_binding(key, map, c"".as_ptr());
            }
        }
    }
}

/// Calls `f` with the name and the quoted command of each bound key of a map. Both are only valid during the call.
unsafe fn each(map: c_int, mut f: impl FnMut(*const c_char, *const c_char)) {
    let mut command = MaybeUninit::<[c_char; LINE]>::uninit();
    let command = command.as_mut_ptr() as *mut c_char;
    let mut buf = [0 as c_char; CHAR_SIZE];
    for key in 0..MAX_KEYS as c_int {
        let bind = *slot(key, map);
        if !bind.is_null() {
            xrs_cmd_quote_string(command, LINE, bind, c"\"\\".as_ptr(), false);
            f(xrs_key_to_string(key, buf.as_mut_ptr(), CHAR_SIZE), command);
        }
    }
}

/// Key_PrintBindList
///
/// # Safety
/// `map` is a bind map.
pub unsafe fn print(map: c_int) {
    each(map, |key, command| {
        if map == 0 {
            Con_Printf(c"^2%s ^7= \"%s\"\n".as_ptr(), key, command);
        } else {
            Con_Printf(c"^3bindmap %d: ^2%s ^7= \"%s\"\n".as_ptr(), map, key, command);
        }
    });
}

/// Text on its way to a file. The C wrote each line by itself, with a system call each.
pub(super) struct Writer {
    file: *mut c_void,
    buf: [MaybeUninit<u8>; 4 * LINE],
    len: usize,
}

impl Writer {
    pub fn new(file: *mut c_void) -> Self {
        Writer { file, buf: [MaybeUninit::uninit(); 4 * LINE], len: 0 }
    }

    /// `text` is shorter than the buffer
    ///
    /// # Safety
    /// The file is open for writing.
    pub unsafe fn put(&mut self, text: &[u8]) {
        if self.len + text.len() > self.buf.len() {
            self.flush();
        }
        let to = &mut self.buf[self.len..self.len + text.len()];
        core::ptr::copy_nonoverlapping(text.as_ptr(), to.as_mut_ptr() as *mut u8, text.len());
        self.len += text.len();
    }

    /// # Safety
    /// The file is open for writing.
    pub unsafe fn flush(&mut self) {
        if self.len > 0 {
            FS_Write(self.file, self.buf.as_ptr() as *const c_void, self.len);
            self.len = 0;
        }
    }
}

/// Key_WriteBindings: the commands that restore all bindings
///
/// # Safety
/// `file` is open for writing.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_write_bindings(file: *mut c_void) {
    let mut out = Writer::new(file);
    out.put(b"unbindall\n");
    for map in 0..MAX_BINDMAPS as c_int {
        each(map, |key, command| {
            if map == 0 {
                out.put(b"bind ");
            } else {
                out.put(b"in_bind ");
                out.put(&[b'0' + map as u8, b' ']);
            }
            out.put(bytes(key));
            // $ needs no escaping: cvars aren't expanded inside of bind
            out.put(b" \"");
            out.put(bytes(command));
            out.put(b"\"\n");
        });
    }
    out.flush();
}

/// the active maps
///
/// # Safety
/// On the main thread.
pub(super) unsafe fn set_maps(fg: c_int, bg: c_int) {
    ACTIVE = [fg, bg];
}
