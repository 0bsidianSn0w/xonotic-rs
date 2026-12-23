// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), VorteX, bones_was_here,
// David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_cmds.c (VM_tokenizebyseparator) and engine/common.c (COM_ReadAndTokenizeLine) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Splitting strings. (tokenize and tokenize_console are the engine's tokenisers, msg/token.rs, in a small C loop.)

use super::{bytes, find_either};
use core::ffi::{c_char, c_int};
use core::ptr::null_mut;

/// tokenizebyseparator: splits `text` at every one of the `num` separators (none empty; the first that fits wins)
/// and stores where each token starts and ends. Text that ends in a separator has no empty token behind it. Returns
/// the number of tokens.
///
/// # Safety
/// All strings are NUL-terminated; `start` and `end` hold `max` numbers.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_tokenizebyseparator(text: *const c_char, separators: *const *const c_char, num: c_int, start: *mut c_int, end: *mut c_int, max: c_int) -> c_int {
    let text = bytes(text);
    let mut seps: [&[u8]; 8] = [&[]; 8];
    let num = (num as usize).min(8);
    for (i, s) in seps[..num].iter_mut().enumerate() {
        *s = bytes(*separators.add(i));
    }
    let seps = &seps[..num];
    // characters a separator starts with: only there the separators are compared
    let mut first = [false; 256];
    for s in seps {
        first[s[0] as usize] = true;
    }
    let next = |from: usize| match seps {
        [] => None,
        [s] => find_either(&text[from..], s[0], s[0]),
        [s, t] => find_either(&text[from..], s[0], t[0]),
        _ => text[from..].iter().position(|&c| first[c as usize]),
    };
    let (mut tokens, mut pos) = (0, 0);
    while tokens < max {
        *start.add(tokens as usize) = pos as c_int;
        let mut hit = None;
        while let Some(n) = next(pos) {
            pos += n;
            hit = seps.iter().find(|s| text[pos..].starts_with(s));
            if hit.is_some() {
                break;
            }
            pos += 1;
        }
        *end.add(tokens as usize) = if hit.is_some() { pos } else { text.len() } as c_int;
        tokens += 1;
        pos += hit.map_or(0, |s| s.len());
        if hit.is_none() || pos >= text.len() {
            break;
        }
    }
    tokens
}

/// ISWHITESPACE of qdefs.h, which includes the terminator
#[inline]
fn white(c: u8) -> bool {
    matches!(c, 0 | b' ' | b'\t' | b'\r' | b'\n')
}

/// `COM_ReadAndTokenizeLine`: splits one line at `text` into words (or "quoted" ones) and moves `text` to the next
/// line. Returns their number, or -1 if there are more than `maxargc` or `tokenbuf` is too small.
///
/// # Safety
/// `*text` is NUL-terminated, `argv` holds `maxargc` pointers, `tokenbuf` `size` bytes, `comment` (what starts a
/// comment) is NUL-terminated or null.
#[no_mangle]
pub unsafe extern "C" fn xrs_com_readandtokenizeline(text: *mut *const c_char, argv: *mut *mut c_char, maxargc: c_int, tokenbuf: *mut c_char, size: c_int, comment: *const c_char) -> c_int {
    let comment: &[u8] = if comment.is_null() { &[] } else { bytes(comment) };
    let mut l = *text as *const u8;
    let line_end = |c: u8| matches!(c, 0 | b'\n' | b'\r');
    let out = tokenbuf as *mut u8;
    let size = size.max(0) as usize;
    let mut len = 0;
    let mut argc = 0;
    while !line_end(*l) {
        if white(*l) {
            l = l.add(1);
            continue;
        }
        // stops at the first difference, so not behind the terminator
        if !comment.is_empty() && comment.iter().enumerate().all(|(i, &c)| *l.add(i) == c) {
            while !line_end(*l) {
                l = l.add(1);
            }
            break;
        }
        if argc >= maxargc {
            return -1;
        }
        *argv.add(argc as usize) = if tokenbuf.is_null() { null_mut() } else { tokenbuf.add(len) };
        argc += 1;
        let quoted = *l == b'"';
        if quoted {
            l = l.add(1);
        }
        while if quoted { *l != 0 && *l != b'"' } else { !white(*l) } {
            if len >= size {
                return -1;
            }
            *out.add(len) = *l;
            len += 1;
            l = l.add(1);
        }
        if quoted && *l == b'"' {
            l = l.add(1);
        }
        if len >= size {
            return -1;
        }
        *out.add(len) = 0;
        len += 1;
    }
    // \n, \r or \r\n
    if *l == b'\r' {
        l = l.add(1);
    }
    if *l == b'\n' {
        l = l.add(1);
    }
    *text = l as *const c_char;
    argc
}
