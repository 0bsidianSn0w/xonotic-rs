// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), VorteX, bones_was_here,
// David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/com_infostring.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Infostrings: \key\value\key\value, used for userinfo, serverinfo and server queries (so also for text straight
//! from the network), and by the infoadd and infoget builtins.
//!
//! InfoString_GetValue skips the first character of every key and value it passes over without looking at it. That
//! is kept: an empty value in the middle swallows the backslash behind it. At the end of the string the C thereby
//! steps over the terminator and searches on in whatever memory follows; here the search ends there.

use super::{bytes, find_either, libc, xrs_vmstr_truncated, MAX_INPUTLINE};
use core::ffi::{c_char, c_int};

extern "C" {
    /// prints one of com_infostring.c's messages (com_infostring.c numbers them)
    fn xrs_infostring_error(code: c_int, key: *const c_char, value: *const c_char);
    /// prints one line of InfoString_Print; `value` null: the string is corrupt
    fn xrs_infostring_print(key: *const c_char, keylen: c_int, value: *const c_char, valuelen: c_int);
}
const GET_NO_ROOM: c_int = 0;
const GET_BACKSLASH: c_int = 1;
const GET_QUOTE: c_int = 2;
const GET_NO_NAME: c_int = 3;
const SET_BACKSLASH: c_int = 4;
const SET_QUOTE: c_int = 5;
const SET_NO_NAME: c_int = 6;
const SET_NO_ROOM: c_int = 7;

/// the next backslash at or after `i`, or the end
#[inline]
fn backslash(b: &[u8], i: usize) -> usize {
    match b.get(i..) {
        Some(rest) => find_either(rest, b'\\', b'\\').map_or(b.len(), |n| i + n),
        None => b.len(),
    }
}

/// is the text at `i` `key` (not empty), up to the end or a backslash?
#[inline]
fn key_at(b: &[u8], i: usize, key: &[u8]) -> bool {
    // most keys differ in the first character
    b.get(i) == Some(&key[0]) && b[i..].starts_with(key) && b.get(i + key.len()).is_none_or(|&c| c == b'\\')
}

/// the value of `key` (not empty), where the C finds it
fn get<'a>(b: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    let mut pos = 0;
    while b.get(pos) == Some(&b'\\') {
        if key_at(b, pos + 1, key) {
            pos += 1 + key.len();
            if pos < b.len() {
                pos += 1; // the backslash before the value
            }
            return Some(&b[pos..backslash(b, pos)]);
        }
        // the key and then the value: over the backslash, over one character whatever it is, to the next backslash
        pos = backslash(b, pos + 2);
        pos = backslash(b, pos + 2);
    }
    None
}

/// `InfoString_GetValue`: copies the value of `key` to `value` (cut to fit) and returns its length, 0 if not found.
///
/// # Safety
/// `buffer` is NUL-terminated, `key` NUL-terminated or null, `value` null or `valuesize` bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_infostring_getvalue(buffer: *const c_char, key: *const c_char, value: *mut c_char, valuesize: usize) -> usize {
    let key = if key.is_null() { c"".as_ptr() } else { key };
    if valuesize < 1 || value.is_null() {
        xrs_infostring_error(GET_NO_ROOM, key, key);
        return 0;
    }
    *value = 0;
    let k = bytes(key);
    let error = if find_either(k, b'\\', b'"').is_some() {
        if k.contains(&b'\\') {
            GET_BACKSLASH
        } else {
            GET_QUOTE
        }
    } else if k.is_empty() {
        GET_NO_NAME
    } else {
        let Some(v) = get(bytes(buffer), k) else { return 0 };
        let n = v.len().min(valuesize - 1);
        core::ptr::copy_nonoverlapping(v.as_ptr(), value as *mut u8, n);
        *value.add(n) = 0;
        return n;
    };
    xrs_infostring_error(error, key, key);
    0
}

/// where `key` stands with its value, or two times the place a new key goes
fn find_for_set(b: &[u8], key: &[u8]) -> (usize, usize) {
    let mut pos = 0;
    while b.get(pos) == Some(&b'\\') {
        if key_at(b, pos + 1, key) {
            let mut end = pos + 1 + key.len();
            if end < b.len() {
                end += 1;
            }
            return (pos, backslash(b, end));
        }
        pos = backslash(b, pos + 1);
        if pos < b.len() {
            pos = backslash(b, pos + 1);
        }
    }
    (pos, pos)
}

/// `InfoString_SetValue`: replaces, adds or (empty value) removes a key.
///
/// # Safety
/// `buffer` is NUL-terminated within its `bufferlength` bytes; `key` and `value` are NUL-terminated or null and not
/// inside `buffer`.
#[no_mangle]
pub unsafe extern "C" fn xrs_infostring_setvalue(buffer: *mut c_char, bufferlength: usize, key: *const c_char, value: *const c_char) {
    let key = if key.is_null() { c"".as_ptr() } else { key };
    let value = if value.is_null() { c"".as_ptr() } else { value };
    let (k, v) = (bytes(key), bytes(value));
    let either = |c: u8| k.contains(&c) || v.contains(&c);
    if either(b'\\') {
        return xrs_infostring_error(SET_BACKSLASH, key, value);
    }
    if either(b'"') {
        return xrs_infostring_error(SET_QUOTE, key, value);
    }
    if k.is_empty() {
        return xrs_infostring_error(SET_NO_NAME, key, value);
    }
    let len = libc::strlen(buffer);
    let (pos, pos2) = find_for_set(core::slice::from_raw_parts(buffer as *const u8, len), k);
    let mut rest = len - pos2;
    if bufferlength <= pos + 1 + k.len() + 1 + v.len() + rest {
        return xrs_infostring_error(SET_NO_ROOM, key, value);
    }
    let b = buffer as *mut u8;
    if v.is_empty() {
        core::ptr::copy(b.add(pos2), b.add(pos), rest + 1);
        return;
    }
    // the C keeps the rest in a MAX_INPUTLINE buffer meanwhile
    let cut = rest >= MAX_INPUTLINE;
    rest = rest.min(MAX_INPUTLINE - 1);
    let keyend = pos + 1 + k.len();
    let valueend = keyend + 1 + v.len();
    core::ptr::copy(b.add(pos2), b.add(valueend), rest);
    *b.add(valueend + rest) = 0;
    if cut {
        xrs_vmstr_truncated(c"InfoString_SetValue".as_ptr(), MAX_INPUTLINE, buffer.add(valueend));
    }
    *b.add(pos) = b'\\';
    core::ptr::copy_nonoverlapping(k.as_ptr(), b.add(pos + 1), k.len());
    *b.add(keyend) = b'\\';
    core::ptr::copy_nonoverlapping(v.as_ptr(), b.add(keyend + 1), v.len());
}

/// `InfoString_Print`: one line for each key.
///
/// # Safety
/// `buffer` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_infostring_printall(buffer: *const c_char) {
    let b = bytes(buffer);
    let at = |i: usize| b.as_ptr().add(i) as *const c_char;
    let cut = |n: usize| n.min(MAX_INPUTLINE - 1) as c_int;
    let mut pos = 0;
    while pos < b.len() {
        let end = if b[pos] == b'\\' { backslash(b, pos + 1) } else { b.len() };
        if end == b.len() {
            return xrs_infostring_print(at(pos), 0, core::ptr::null(), 0);
        }
        let next = backslash(b, end + 1);
        xrs_infostring_print(at(pos + 1), cut(end - pos - 1), at(end + 1), cut(next - end - 1));
        pos = next;
    }
}
