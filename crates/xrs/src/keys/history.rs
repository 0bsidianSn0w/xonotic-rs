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

//! The commands typed before: loading and saving them, going through them, searching.

use super::bindings::Writer;
use super::engine::*;
use super::{input, LINE};
use crate::console::buffer::line;
use crate::fsys::pattern::matches;
use core::ffi::{c_char, c_int, c_void};
use core::ptr::{addr_of, addr_of_mut};

/// the text of a line (it isn't terminated: the next one starts where its terminator was)
unsafe fn text<'a>(i: c_int) -> &'a [u8] {
    let l = line(addr_of!(history), i);
    let s = core::slice::from_raw_parts((*l).start as *const u8, (*l).len);
    // (lines from before `history -c` can be partly overwritten)
    &s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())]
}

/// Prints a line with its number, `color` in front
unsafe fn print(color: *const c_char, i: c_int) {
    let s = text(i);
    Con_Printf(c"%s%4i^7 %.*s\n".as_ptr(), color, i + 1, s.len() as c_int, s.as_ptr());
}

/// Adds the commands of a file, one per line
///
/// # Safety
/// `file` is open for reading, the history is initialized.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_history_load(file: *mut c_void) {
    let (mut buf, mut used) = ([0u8; LINE], 0);
    let mut chunk = [0u8; 4096];
    loop {
        let n = FS_Read(file, chunk.as_mut_ptr() as *mut c_void, chunk.len());
        // the end of the file ends the last line
        let read = if n > 0 { &chunk[..n as usize] } else { b"\n" };
        for &c in read {
            if !matches!(c, 0 | b'\r' | b'\n') {
                if used < LINE - 1 {
                    buf[used] = c;
                    used += 1;
                }
            } else if used > 0 {
                ConBuffer_AddLine(addr_of_mut!(history), buf.as_ptr() as *const c_char, used as c_int, 0);
                used = 0;
            }
        }
        if n <= 0 {
            return;
        }
    }
}

/// Writes all commands to a file
///
/// # Safety
/// `file` is open for writing.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_history_save(file: *mut c_void) {
    let mut out = Writer::new(file);
    for i in 0..history.lines_count {
        out.put(text(i));
        out.put(b"\n");
    }
    out.flush();
}

/// Key_History_Push: adds the edited line, except for what nobody wants to find there, and shows it in the console
pub(super) unsafe fn push() {
    let all = addr_of!(key_line);
    let s = &(&*all)[..input::len(&*all)];
    let is = |command: &[u8]| s.strip_prefix(command).is_some_and(|rest| rest.is_empty() || rest[0] == b' ');
    if key_line[1] != 0 && !is(b"]quit") && !is(b"]rcon_password") {
        ConBuffer_AddLine(addr_of_mut!(history), (all as *const c_char).add(1), s.len() as c_int - 1, 0);
    }
    Con_Printf(c"%s\n".as_ptr(), all as *const c_char);
    history_line = -1;
    history_matchfound = false;
}

/// dp_strlcpy
unsafe fn copy(to: &mut [u8], from: &[u8]) {
    let n = from.len().min(to.len() - 1);
    to[..n].copy_from_slice(&from[..n]);
    to[n] = 0;
    if n < from.len() {
        Con_Printf(c"^3%s:%u: src string unterminated or truncated to %lu bytes: \"%s\"\n".as_ptr(), c"Key_History".as_ptr(), 0u32, n as core::ffi::c_ulong, to.as_ptr());
    }
}

/// Puts `from` behind the prompt
unsafe fn edit(from: &[u8]) {
    let to = &mut *addr_of_mut!(key_line);
    copy(&mut to[1..], from);
    key_linepos = input::len(to) as c_int;
}

/// the edited line without the prompt
unsafe fn edited<'a>() -> &'a [u8] {
    let s = &(&*addr_of!(key_line))[1..];
    &s[..input::len(s)]
}

/// keeps the line that was being typed when leaving it
unsafe fn save_new_line() {
    if history_line == -1 {
        copy(&mut *addr_of_mut!(history_savedline), edited());
    }
}

/// Key_History_Get_foundCommand: gets the line a search has found
unsafe fn get_found() -> bool {
    if !history_matchfound {
        return false;
    }
    edit(text(history_line));
    history_matchfound = false;
    true
}

unsafe fn go_to(i: c_int) {
    history_line = i;
    edit(text(i));
}

/// Key_History_Up
pub(super) unsafe fn up() {
    save_new_line();
    if get_found() {
        return;
    }
    if history_line == -1 {
        history_line = history.lines_count - 1;
        if history_line != -1 {
            go_to(history_line);
        }
    } else if history_line > 0 {
        go_to(history_line - 1);
    }
}

/// Key_History_Down
pub(super) unsafe fn down() {
    if history_line == -1 || get_found() {
        return;
    }
    if history_line < history.lines_count - 1 {
        go_to(history_line + 1);
    } else {
        history_line = -1;
        let saved = &*addr_of!(history_savedline);
        edit(&saved[..input::len(saved)]);
    }
}

/// Key_History_First
pub(super) unsafe fn first() {
    save_new_line();
    if history.lines_count > 0 {
        go_to(0);
    }
}

/// Key_History_Last
pub(super) unsafe fn last() {
    save_new_line();
    if history.lines_count > 0 {
        go_to(history.lines_count - 1);
    }
}

/// What a search looks for: the edited line as a pattern, or anywhere in a command if it has no wildcards
struct Pattern {
    /// the size matters: longer text is cut (and the terminal told)
    buf: [u8; 1024],
    whole: bool,
}

impl Pattern {
    unsafe fn new() -> Self {
        let s = edited();
        let mut p = Pattern { buf: [0; 1024], whole: s.iter().any(|c| matches!(c, b'*' | b'?')) };
        if s.is_empty() {
            p.buf[0] = b'*';
        } else if !p.whole {
            dpsnprintf(p.buf.as_mut_ptr() as *mut c_char, p.buf.len(), c"*%s*".as_ptr(), s.as_ptr());
        }
        p
    }

    unsafe fn matches(&self, i: c_int) -> bool {
        let pattern = if self.whole { edited() } else { &self.buf[..input::len(&self.buf)] };
        matches(text(i), pattern, true, |_| false, false)
    }
}

/// whether the last search was for something else; remembers the new text
unsafe fn new_search() -> bool {
    let last = &mut *addr_of_mut!(history_searchstring);
    let s = edited();
    if s == &last[..input::len(last)] {
        return false;
    }
    copy(last, s);
    true
}

/// Shows a match. Up or down then gets it; the search can also go on.
unsafe fn found(i: c_int) {
    print(c"^2".as_ptr(), i);
    history_line = i;
    history_matchfound = true;
}

/// Key_History_Find_Backwards
pub(super) unsafe fn find_backwards() {
    save_new_line();
    let mut i = if new_search() || history_line == -1 { history.lines_count } else { history_line } - 1;
    let pattern = Pattern::new();
    while i >= 0 {
        if pattern.matches(i) {
            return found(i);
        }
        i -= 1;
    }
}

/// Key_History_Find_Forwards
pub(super) unsafe fn find_forwards() {
    if history_line == -1 {
        return;
    }
    let mut i = if new_search() { 0 } else { history_line + 1 };
    let pattern = Pattern::new();
    while i < history.lines_count {
        if pattern.matches(i) {
            return found(i);
        }
        i += 1;
    }
}

/// Key_History_Find_All
pub(super) unsafe fn find_all() {
    Con_Printf(c"History commands containing \"%s\":\n".as_ptr(), edited().as_ptr());
    let pattern = Pattern::new();
    let mut count = 0;
    let mut i = 0;
    while i < history.lines_count {
        if pattern.matches(i) {
            print(if i == history_line { c"^2".as_ptr() } else { c"^3".as_ptr() }, i);
            count += 1;
        }
        i += 1;
    }
    Con_Printf(c"%i result%s\n\n".as_ptr(), count, if count != 1 { c"s".as_ptr() } else { c"".as_ptr() });
}

/// Key_History_f: the last `count` commands, or all
pub(super) unsafe fn list(count: Option<c_int>) {
    let mut i = match count {
        Some(n) if (0..=history.lines_count).contains(&n) => history.lines_count - n,
        _ => 0,
    };
    while i < history.lines_count {
        print(c"^3".as_ptr(), i);
        i += 1;
    }
    Con_Printf(c"\n".as_ptr());
}
