// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk), bones_was_here and EvilTypeGuy
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cmd.h, engine/cvar.h and engine/com_list.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The engine's structs this port works on. cmd.c and cvar.c check the layouts with static asserts.

use crate::sys::cvar_s;
use core::ffi::{c_char, c_int, c_uint, c_void};
use core::mem::offset_of;

/// MAX_INPUTLINE (cmd.c checks it, and the next three)
pub const MAX_INPUTLINE: usize = 16384;
pub const MAX_ARGS: usize = 80;
pub const MAX_ALIAS_NAME: usize = 32;
/// CMD_TOKENIZELENGTH
pub const TOKENIZE_LENGTH: usize = MAX_INPUTLINE + MAX_ARGS;
/// CVAR_HASHSIZE: every value a 16-bit CRC can have, so a hash needs no reduction
pub const HASH_SIZE: usize = 65536;

pub const CF_ARCHIVE: c_uint = 1 << 5;
pub const CF_READONLY: c_uint = 1 << 6;
pub const CF_PERSISTENT: c_uint = 1 << 10;
pub const CF_PRIVATE: c_uint = 1 << 11;
pub const CF_REGISTERED: c_uint = 1 << 29;
pub const CF_DEFAULTSET: c_uint = 1 << 30;
pub const CF_ALLOCATED: c_uint = 1 << 31;

/// llist_t
#[repr(C)]
pub struct List {
    pub prev: *mut List,
    pub next: *mut List,
}

impl List {
    /// List_Is_Empty
    ///
    /// # Safety
    /// `list` is an initialized list head.
    #[inline]
    pub unsafe fn is_empty(list: *const List) -> bool {
        (*list).next as *const List == list
    }

    /// List_Move_Tail
    ///
    /// # Safety
    /// `node` is linked (maybe only to itself) and so is `head`.
    #[inline]
    pub unsafe fn move_tail(node: *mut List, head: *mut List) {
        (*(*node).next).prev = (*node).prev;
        (*(*node).prev).next = (*node).next;
        let last = (*head).prev;
        (*head).prev = node;
        (*node).next = head;
        (*node).prev = last;
        (*last).next = node;
    }

    /// moves all nodes of `list` behind `at`, which is a node or the head of another list
    ///
    /// # Safety
    /// Both are linked, and `list` isn't used any more after this.
    #[inline]
    pub unsafe fn splice(list: *mut List, at: *mut List) {
        if List::is_empty(list) {
            return;
        }
        let (first, last, next) = ((*list).next, (*list).prev, (*at).next);
        (*first).prev = at;
        (*at).next = first;
        (*last).next = next;
        (*next).prev = last;
    }
}

/// cvar_hash_t as it is with XRS_RUST: the name it was linked under is in it, so a lookup touches neither the cvar
/// nor its name before it knows that it found the right one
#[repr(C)]
pub struct HashNode {
    pub cvar: *mut cvar_s,
    pub next: *mut HashNode,
    pub name_len: c_uint,
    /// name_len characters and a terminator
    pub name: [u8; 0],
}

/// cvar_state_t
#[repr(C)]
pub struct CvarState {
    /// sorted by name (strcmp)
    pub vars: *mut cvar_s,
    pub hashtable: [*mut HashNode; HASH_SIZE],
}

/// cmd_alias_t
#[repr(C)]
pub struct Alias {
    pub next: *mut Alias,
    pub name: [c_char; MAX_ALIAS_NAME],
    pub value: *mut c_char,
    pub initstate: bool,
    pub initialvalue: *mut c_char,
}

/// cmd_function_t
#[repr(C)]
pub struct Function {
    pub flags: c_uint,
    pub next: *mut Function,
    pub name: *const c_char,
    pub description: *const c_char,
    pub function: *const c_void,
    pub qcfunc: bool,
    pub overridden: *mut Function,
    pub autofunc: bool,
    pub initstate: bool,
}

/// cmd_userdefined_t
#[repr(C)]
pub struct UserDefined {
    pub qc_functions: *mut Function,
    /// sorted by name
    pub alias: *mut Alias,
}

/// cmd_buf_t
#[repr(C)]
pub struct CmdBuf {
    pub start: List,
    pub deferred: List,
    pub free: List,
    pub wait: bool,
    pub maxsize: usize,
    pub size: usize,
    pub tokenizebuffer: [c_char; TOKENIZE_LENGTH],
    pub tokenizebufferpos: c_int,
    pub deferred_oldtime: f64,
    pub lock: *mut c_void,
}

/// cmd_state_t
#[repr(C)]
pub struct CmdState {
    pub mempool: *mut c_void,
    pub argc: c_int,
    pub cmdline: *const c_char,
    pub argv: [*const c_char; MAX_ARGS],
    pub null_string: *const c_char,
    pub args: *const c_char,
    pub source: c_uint,
    pub cbuf: *mut CmdBuf,
    pub userdefined: *mut UserDefined,
    /// sorted by name
    pub engine_functions: *mut Function,
    pub cvars: *mut CvarState,
    pub cvars_flagsmask: c_uint,
    pub cmd_flagsmask: c_uint,
    /// runs a function; false if it doesn't want to
    pub handle: unsafe extern "C" fn(*mut CmdState, *mut Function, *const c_char, usize, c_uint) -> bool,
}

impl CmdState {
    /// Cmd_Argv
    #[inline]
    pub fn argv(&self, i: usize) -> *const c_char {
        if (i as i64) < self.argc as i64 {
            self.argv[i]
        } else {
            self.null_string
        }
    }
}

/// cmd_input_t: one command waiting in a buffer. `list` comes first, so a List pointer is one to its node.
#[repr(C)]
pub struct CmdInput {
    pub list: List,
    pub source: *mut CmdState,
    pub delay: f32,
    pub size: usize,
    pub length: usize,
    pub text: *mut c_char,
    pub pending: bool,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(offset_of!(HashNode, name_len) == 16 && offset_of!(HashNode, name) == 20);
    assert!(core::mem::size_of::<CvarState>() == 8 + 8 * HASH_SIZE);
    assert!(core::mem::size_of::<Alias>() == 64 && offset_of!(Alias, value) == 40 && offset_of!(Alias, initstate) == 48);
    assert!(core::mem::size_of::<Function>() == 64 && offset_of!(Function, next) == 8 && offset_of!(Function, name) == 16 && offset_of!(Function, description) == 24);
    assert!(core::mem::size_of::<CmdBuf>() == 16560 && offset_of!(CmdBuf, free) == 32 && offset_of!(CmdBuf, size) == 64 && offset_of!(CmdBuf, tokenizebuffer) == 72 && offset_of!(CmdBuf, tokenizebufferpos) == 16536);
    assert!(core::mem::size_of::<CmdState>() == 736 && offset_of!(CmdState, argc) == 8 && offset_of!(CmdState, cmdline) == 16 && offset_of!(CmdState, argv) == 24 && offset_of!(CmdState, null_string) == 664 && offset_of!(CmdState, args) == 672);
    assert!(offset_of!(CmdState, cbuf) == 688 && offset_of!(CmdState, userdefined) == 696 && offset_of!(CmdState, engine_functions) == 704 && offset_of!(CmdState, cvars) == 712 && offset_of!(CmdState, cvars_flagsmask) == 720 && offset_of!(CmdState, handle) == 728);
    assert!(offset_of!(Function, function) == 32 && offset_of!(Function, overridden) == 48 && offset_of!(Function, initstate) == 57 && offset_of!(Alias, initialvalue) == 56);
    assert!(offset_of!(CmdBuf, maxsize) == 56 && offset_of!(CmdBuf, deferred_oldtime) == 16544);
    assert!(core::mem::size_of::<CmdInput>() == 64 && offset_of!(CmdInput, source) == 16 && offset_of!(CmdInput, size) == 32 && offset_of!(CmdInput, length) == 40 && offset_of!(CmdInput, text) == 48 && offset_of!(CmdInput, pending) == 56);
};
