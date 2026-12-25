// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk), bones_was_here and EvilTypeGuy
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cmd.c and engine/common.c (dp_ustr2stp) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Console commands and cvars (replaces the text handling and the lookups of engine/cmd.c and engine/cvar.c).

//! The command buffer: a list of commands, each a node with its text. Text that is added is split at line ends and
//! at semicolons outside of quotes, without its // comments.

use super::engine::{warn_text, xrs_cbuf_alloc_node, xrs_cbuf_realloc_text, Cbuf_Lock, Cbuf_Unlock, Con_Printf};
use super::types::{CmdBuf, CmdInput, CmdState, List};
use crate::vmstr::bytes;
use core::ffi::{c_char, c_uint, c_ulong};
use core::ptr::{addr_of_mut, null_mut};

/// characters that may mean something when splitting text
static SPECIAL: [bool; 256] = {
    let mut t = [false; 256];
    let chars = b"\0\r\n;/\"";
    let mut i = 0;
    while i < chars.len() {
        t[chars[i] as usize] = true;
        i += 1;
    }
    t
};

/// Cbuf_LinkString: adds a command to the end of the list `head`, or to the text of `existing` if that waits for its
/// line to be continued (`leavepending`).
///
/// # Safety
/// `cmd` is an interpreter of the engine, `head` a list of its command buffer or one that will be joined to it,
/// `existing` null or a node, `text` has `size` bytes that aren't the text of a node.
#[no_mangle]
pub unsafe extern "C" fn xrs_cbuf_link(cmd: *mut CmdState, head: *mut List, existing: *mut CmdInput, text: *const c_char, leavepending: bool, size: c_uint) {
    let cbuf = (*cmd).cbuf;
    let size = size as usize;
    let node = if !existing.is_null() && (*existing).pending {
        existing
    } else {
        // used nodes keep their memory, so playing doesn't allocate
        let free = &raw mut (*cbuf).free;
        let node = if List::is_empty(free) {
            let node = xrs_cbuf_alloc_node();
            (*node).list.prev = node as *mut List;
            (*node).list.next = node as *mut List;
            node
        } else {
            (*free).next as *mut CmdInput
        };
        (*node).length = 0;
        (*node).source = cmd;
        List::move_tail(node as *mut List, head);
        node
    };

    let node = &mut *node;
    let offset = node.length;
    node.length += size;
    if node.size < node.length {
        node.text = xrs_cbuf_realloc_text(node.text, node.length + 1);
        node.size = node.length;
    }
    (*cbuf).size += size;
    core::ptr::copy_nonoverlapping(text, node.text.add(offset), size);
    *node.text.add(node.length) = 0;
    node.pending = leavepending;
}

/// Cbuf_ParseText: splits text into commands and links them. If the text ends within a line, its last command can be
/// left waiting for more.
///
/// # Safety
/// As `xrs_cbuf_link`; `text` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cbuf_parse(cmd: *mut CmdState, head: *mut List, existing: *mut CmdInput, text: *const c_char, allowpending: bool) {
    let text = text as *const u8;
    let mut pos = 0;
    // one command per turn
    loop {
        let start = pos;
        let mut quotes = false;
        let end = loop {
            while !SPECIAL[*text.add(pos) as usize] {
                pos += 1;
            }
            match *text.add(pos) {
                b'/' => {
                    // a comment starts after white space only, so that http://... needs no quotes
                    if !quotes && *text.add(pos + 1) == b'/' && (pos == 0 || matches!(*text.add(pos - 1), b' ' | b'\t' | b'\r' | b'\n')) {
                        let end = pos;
                        while !matches!(*text.add(pos), 0 | b'\r' | b'\n') {
                            pos += 1;
                        }
                        break end;
                    }
                }
                b'"' => {
                    if pos == 0 || *text.add(pos - 1) != b'\\' {
                        quotes = !quotes;
                    }
                }
                b';' if quotes => {}
                _ => break pos,
            }
            pos += 1;
        };
        let last = *text.add(pos) == 0;
        if end > start {
            xrs_cbuf_link(cmd, head, existing, text.add(start) as *const c_char, last && allowpending, (end - start) as c_uint);
        } else if !last && !existing.is_null() {
            // the line that waited ends here
            (*existing).pending = false;
        }
        if last {
            return;
        }
        pos += 1;
    }
}

/// adds text at the end of the buffer, or `front` of everything
unsafe fn add(cmd: *mut CmdState, text: *const c_char, front: bool) {
    let cbuf = (*cmd).cbuf;
    if (*cbuf).size + bytes(text).len() > (*cbuf).maxsize {
        let kb = ((*cbuf).maxsize / 1024) as c_ulong;
        if front {
            Con_Printf(warn_text!("Cbuf_InsertText: input too large, %luKB ought to be enough for anybody.\n"), kb);
        } else {
            Con_Printf(warn_text!("Cbuf_AddText: input too large, %luKB ought to be enough for anybody.\n"), kb);
        }
        return;
    }
    Cbuf_Lock(cbuf);
    let mut new = List { prev: null_mut(), next: null_mut() };
    let list = &raw mut new;
    (*list).prev = list;
    (*list).next = list;
    let start = addr_of_mut!((*cbuf).start);
    // a command that waits for its line to be continued; in front there never is one that has to stay so
    let existing = match (List::is_empty(start), front) {
        (true, _) => null_mut(),
        (_, false) => (*start).prev,
        (_, true) => (*start).next,
    };
    xrs_cbuf_parse(cmd, list, existing as *mut CmdInput, text, !front);
    List::splice(list, if front { start } else { (*start).prev });
    Cbuf_Unlock(cbuf);
}

/// Cbuf_AddText: adds text at the end of the buffer. If its last line doesn't end, what is added next continues it.
///
/// # Safety
/// `cmd` is an interpreter of the engine, `text` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cbuf_add_text(cmd: *mut CmdState, text: *const c_char) {
    add(cmd, text, false);
}

/// Cbuf_InsertText: adds text in front of everything, so that it runs next
///
/// # Safety
/// As `xrs_cbuf_add_text`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cbuf_insert_text(cmd: *mut CmdState, text: *const c_char) {
    add(cmd, text, true);
}

/// Cbuf_Clear
///
/// # Safety
/// `cbuf` is the engine's.
#[no_mangle]
pub unsafe extern "C" fn xrs_cbuf_clear(cbuf: *mut CmdBuf) {
    for list in [addr_of_mut!((*cbuf).start), addr_of_mut!((*cbuf).deferred)] {
        while !List::is_empty(list) {
            List::move_tail((*list).next, addr_of_mut!((*cbuf).free));
        }
    }
    (*cbuf).size = 0;
}
