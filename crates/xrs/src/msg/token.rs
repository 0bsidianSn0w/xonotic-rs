// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/common.c (COM_ParseToken_*) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The tokenisers. Each reads one token from NUL-terminated text into the engine's com_token (cut to its size, the
//! rest of the token skipped) and moves the text pointer behind it, or to null at the end of the text.
//!
//! One difference from the C: a quoted string whose text ends right after a backslash. The C stores the terminator
//! as the escaped character and reads on into whatever follows in memory; here the token ends there.

use core::ffi::{c_char, c_uint};
use core::ptr::null;

/// sizeof(com_token), MAX_INPUTLINE (common.c checks it)
pub const TOKEN_SIZE: usize = 16384;
/// longest token that fits with its terminator
const MAX_LEN: usize = TOKEN_SIZE - 1;

/// ISWHITESPACE of qdefs.h, which includes the terminator
const WHITE: u8 = 1;
/// the characters that are tokens of their own in QuakeC
const PUNCT: u8 = 2;
/// what may end or interrupt a quoted string: the terminator, both quotes, the backslash
const QUOTED: u8 = 4;
static CLASS: [u8; 256] = {
    let mut t = [0u8; 256];
    let white = b"\0 \t\r\n";
    let punct = b"{})(][:,;";
    let mut i = 0;
    while i < white.len() {
        t[white[i] as usize] = WHITE;
        i += 1;
    }
    i = 0;
    while i < punct.len() {
        t[punct[i] as usize] = PUNCT;
        i += 1;
    }
    t[0] |= QUOTED;
    t[b'"' as usize] |= QUOTED;
    t[b'\'' as usize] |= QUOTED;
    t[b'\\' as usize] |= QUOTED;
    t
};

#[inline(always)]
fn is(c: u8, class: u8) -> bool {
    CLASS[c as usize] & class != 0
}

/// the token being written
pub(crate) struct Token {
    pub(crate) text: *mut u8,
    pub(crate) len: usize,
}

impl Token {
    /// appends a character if there is room
    #[inline(always)]
    unsafe fn push(&mut self, c: u8) {
        if self.len < MAX_LEN {
            *self.text.add(self.len) = c;
            self.len += 1;
        }
    }

    /// everything up to the next character of `stop` (a class that includes the terminator)
    #[inline(always)]
    unsafe fn run(&mut self, mut p: *const u8, stop: u8) -> *const u8 {
        while self.len < MAX_LEN {
            let c = *p;
            if is(c, stop) {
                return p;
            }
            *self.text.add(self.len) = c;
            self.len += 1;
            p = p.add(1);
        }
        while !is(*p, stop) {
            p = p.add(1);
        }
        p
    }
}

/// from anywhere in a // comment to its line end (or the end of the text)
#[inline(always)]
unsafe fn skip_line(mut p: *const u8) -> *const u8 {
    while !matches!(*p, 0 | b'\n' | b'\r') {
        p = p.add(1);
    }
    p
}

/// what differs between COM_ParseToken_Simple and COM_ParseToken_QuakeC
#[derive(Clone, Copy)]
pub(crate) struct Syntax {
    /// line ends are tokens
    pub(crate) newlines: bool,
    /// \n, \t and \<any> in quoted strings
    pub(crate) backslash: bool,
    pub(crate) comments: bool,
    /// ' quotes as " does, and PUNCT characters are tokens
    pub(crate) quakec: bool,
}

/// Returns the text behind the token, or null at the end of the text.
///
/// # Safety
/// `p` is NUL-terminated, `out.text` has TOKEN_SIZE bytes and doesn't overlap it.
#[inline(always)]
pub(crate) unsafe fn parse(mut p: *const u8, syn: Syntax, out: &mut Token) -> *const u8 {
    let mut c;
    loop {
        c = *p;
        while is(c, WHITE) {
            if c == 0 {
                return null();
            }
            if syn.newlines && (c == b'\n' || c == b'\r') {
                break;
            }
            p = p.add(1);
            c = *p;
        }
        if c == b'/' && syn.comments {
            if *p.add(1) == b'/' {
                p = skip_line(p);
                continue;
            }
            if *p.add(1) == b'*' {
                // the search starts at the *, so "/*/" is a whole comment
                p = p.add(1);
                while *p != 0 && !(*p == b'*' && *p.add(1) == b'/') {
                    p = p.add(1);
                }
                if *p != 0 {
                    p = p.add(2);
                }
                continue;
            }
        }
        break;
    }

    if c == b'"' || (syn.quakec && c == b'\'') {
        let quote = c;
        p = p.add(1);
        loop {
            p = out.run(p, QUOTED);
            c = *p;
            if c == quote {
                return p.add(1);
            }
            if c == b'\\' && syn.backslash {
                p = p.add(1);
                c = match *p {
                    b'n' => b'\n',
                    b't' => b'\t',
                    c => c,
                };
            }
            if c == 0 {
                return p;
            }
            out.push(c);
            p = p.add(1);
        }
    }
    if c == b'\r' || c == b'\n' {
        // a line end, in any of its forms, is the token "\n"
        out.push(b'\n');
        return p.add(if c == b'\r' && *p.add(1) == b'\n' { 2 } else { 1 });
    }
    if syn.quakec && is(c, PUNCT) {
        out.push(c);
        return p.add(1);
    }
    out.run(p, if syn.quakec { WHITE | PUNCT } else { WHITE })
}

/// COM_ParseToken_Console's rules: only // comments, and only \" and \\ are escapes
///
/// # Safety
/// As `parse`.
#[inline(always)]
unsafe fn parse_console(mut p: *const u8, out: &mut Token) -> *const u8 {
    let mut c;
    loop {
        c = *p;
        while is(c, WHITE) {
            if c == 0 {
                return null();
            }
            p = p.add(1);
            c = *p;
        }
        if c == b'/' && *p.add(1) == b'/' {
            p = skip_line(p);
            continue;
        }
        break;
    }
    if c != b'"' {
        return out.run(p, WHITE);
    }
    p = p.add(1);
    loop {
        p = out.run(p, QUOTED);
        c = *p;
        if c == b'"' {
            return p.add(1);
        }
        if c == 0 {
            return p;
        }
        if c == b'\\' && matches!(*p.add(1), b'"' | b'\\') {
            p = p.add(1);
            c = *p;
        }
        out.push(c);
        p = p.add(1);
    }
}

/// The state every tokeniser leaves: the token terminated, its length, the text pointer; false at the end of the text.
#[inline(always)]
unsafe fn next(datapointer: *mut *const c_char, token: *mut c_char, token_len: *mut c_uint, f: impl FnOnce(*const u8, &mut Token) -> *const u8) -> bool {
    let data = *datapointer as *const u8;
    let mut out = Token { text: token as *mut u8, len: 0 };
    let end = if data.is_null() { data } else { f(data, &mut out) };
    *token.add(out.len) = 0;
    *token_len = out.len as c_uint;
    *datapointer = end as *const c_char;
    !end.is_null()
}

/// COM_ParseToken_Simple
///
/// # Safety
/// `*datapointer` is null or NUL-terminated text; `token` is com_token (TOKEN_SIZE bytes, not overlapping the text)
/// and `token_len` com_token_len.
#[no_mangle]
pub unsafe extern "C" fn xrs_com_parsetoken_simple(datapointer: *mut *const c_char, returnnewline: bool, parsebackslash: bool, parsecomments: bool, token: *mut c_char, token_len: *mut c_uint) -> bool {
    let syn = Syntax { newlines: returnnewline, backslash: parsebackslash, comments: parsecomments, quakec: false };
    next(datapointer, token, token_len, |p, out| parse(p, syn, out))
}

/// COM_ParseToken_QuakeC, and COM_ParseToken_VM_Tokenize, which has the same rules
///
/// # Safety
/// As `xrs_com_parsetoken_simple`.
#[no_mangle]
pub unsafe extern "C" fn xrs_com_parsetoken_quakec(datapointer: *mut *const c_char, returnnewline: bool, token: *mut c_char, token_len: *mut c_uint) -> bool {
    let syn = Syntax { newlines: returnnewline, backslash: true, comments: true, quakec: true };
    next(datapointer, token, token_len, |p, out| parse(p, syn, out))
}

/// COM_ParseToken_Console
///
/// # Safety
/// As `xrs_com_parsetoken_simple`.
#[no_mangle]
pub unsafe extern "C" fn xrs_com_parsetoken_console(datapointer: *mut *const c_char, token: *mut c_char, token_len: *mut c_uint) -> bool {
    next(datapointer, token, token_len, |p, out| parse_console(p, out))
}
