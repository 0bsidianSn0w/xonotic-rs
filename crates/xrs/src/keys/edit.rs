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

//! Editing a line: the console's, which starts with the prompt `]`, or the chat's. The cursor counts bytes.
//!
//! Lines are NUL-terminated and end within their buffer: its last byte is always 0. The cursor can be behind the
//! terminator (a typed character that has no byte without utf8_enable is stored as a NUL), so what is left there
//! from longer lines matters, and is moved the way the C moves it.

use super::LINE;
use crate::utf8::{u8_bytelen, u8_charidx, u8_fromchar, u8_prevbyte};
use core::ffi::{c_char, c_int, c_void};

unsafe extern "C" {
    /// the C library's, fast for long lines
    fn memchr(s: *const c_void, c: c_int, n: usize) -> *const c_void;
}

pub type Buffer = [u8; LINE];

/// length of a NUL-terminated text in a buffer
#[inline]
pub fn len(s: &[u8]) -> usize {
    // SAFETY: within the slice
    let end = unsafe { memchr(s.as_ptr() as *const c_void, 0, s.len()) };
    if end.is_null() {
        s.len()
    } else {
        end as usize - s.as_ptr() as usize
    }
}

/// length of the text from `pos` on
#[inline]
pub fn len_from(line: &Buffer, pos: usize) -> usize {
    len(&line[pos..])
}

/// bytes of the character at `pos`
#[inline]
fn char_len(line: &Buffer, pos: usize) -> usize {
    // SAFETY: the buffer ends with a 0
    unsafe { u8_bytelen(line[pos..].as_ptr() as *const c_char, 1) }
}

/// what ends a word
#[inline]
fn separator(c: u8) -> bool {
    matches!(c, b'"' | b';' | b' ' | b'\'')
}

/// length of the color code at `pos`, or 0
fn color_code(line: &Buffer, pos: usize) -> usize {
    let s = &line[pos..];
    match s {
        [b'^', d, ..] if d.is_ascii_digit() => 2,
        [b'^', b'x', r, g, b, ..] if [r, g, b].iter().all(|c| c.is_ascii_hexdigit()) => 5,
        _ => 0,
    }
}

/// Key_AddChar: puts a character at `pos`, or over what is there. Returns the new cursor.
pub fn add_char(line: &mut Buffer, pos: usize, unicode: c_int, insert: bool) -> usize {
    if pos >= LINE - 1 {
        return pos;
    }
    let mut buf = [0u8; 16];
    // SAFETY: the buffer's size is given
    let n = unsafe { u8_fromchar(unicode as u32, buf.as_mut_ptr() as *mut c_char, buf.len()) } as usize;
    if n == 0 {
        return pos;
    }
    let mut len = len_from(line, pos);
    if insert || len == 0 {
        len += 1; // with the terminator
        if pos + len + n >= LINE {
            return pos;
        }
        line.copy_within(pos..pos + len, pos + n);
    } else if pos + len + n - char_len(line, pos) >= LINE {
        return pos;
    }
    line[pos..pos + n].copy_from_slice(&buf[..n]);
    if n > len {
        // (also cuts off a last character that a longer one is inserted in front of)
        line[pos + n] = 0;
    }
    pos + n
}

/// Puts `text` at `pos`, as much as fits; line ends become semicolons. What gets pushed out of the buffer is lost.
pub fn paste(line: &mut Buffer, pos: usize, text: &[u8]) -> usize {
    let n = text.len().min((LINE - 1).saturating_sub(pos));
    if n == 0 {
        return pos;
    }
    line.copy_within(pos..LINE - n, pos + n);
    for (i, to) in line[pos..pos + n].iter_mut().enumerate() {
        *to = match text[i] {
            b'\n' if i > 0 && text[i - 1] == b'\r' => b' ',
            b'\n' | b'\r' | 8 => b';',
            c => c,
        };
    }
    line[LINE - 1] = 0;
    pos + n
}

/// The cvar name around the cursor: where it starts and ends
pub fn word_at(line: &Buffer, pos: usize) -> (usize, usize) {
    let mut start = pos.max(1) - 1;
    while start > 0 && !separator(line[start]) {
        start -= 1;
    }
    start += 1;
    let len = line[start..].iter().position(|c| *c == 0 || separator(*c)).unwrap_or(0);
    (start, start + len)
}

/// Inserts a space and `text` at `pos`; None if there is no room
pub fn insert_value(line: &mut Buffer, pos: usize, text: &[u8]) -> Option<usize> {
    let rest = len_from(line, pos);
    let end = pos + 1 + text.len();
    if end + rest >= LINE {
        return None;
    }
    line.copy_within(pos..pos + rest, end);
    line[pos] = b' ';
    line[pos + 1..end].copy_from_slice(text);
    line[end + rest] = 0;
    Some(end)
}

/// where the character before `pos` starts; the text starts at `start` (the prompt isn't part of it)
fn previous(line: &Buffer, start: usize, pos: usize) -> usize {
    // u8_prevbyte goes through all characters from the start; mostly they are plain ASCII, which can be seen at once
    if pos > start && line[start..pos].iter().fold(true, |ascii, c| ascii & (c.wrapping_sub(1) < 0x7f)) {
        return pos - 1;
    }
    // SAFETY: the buffer ends with a 0
    start + unsafe { u8_prevbyte(line[start..].as_ptr() as *const c_char, pos - start) }
}

/// one character to the left
pub fn left(line: &Buffer, start: usize, pos: usize) -> usize {
    if pos <= start + 1 {
        return start;
    }
    previous(line, start, pos)
}

/// one word to the left
pub fn left_word(line: &Buffer, start: usize, pos: usize) -> usize {
    if pos <= start + 1 {
        return start;
    }
    let mut p = pos - 1;
    while p > start && separator(line[p]) {
        p -= 1;
    }
    while p > start {
        p -= 1;
        if separator(line[p]) {
            return p + 1;
        }
    }
    start
}

/// one character to the left, ignoring color codes
pub fn left_visible(line: &Buffer, start: usize, pos: usize) -> usize {
    if pos <= start + 1 {
        return start;
    }
    // the last byte of what is to the left of the new cursor; may end up in front of the text
    let mut p = previous(line, start, pos) as isize;
    let first = start as isize;
    let at = |i: isize| line[i as usize];
    while p > first {
        if at(p - 1) == b'^' && at(p).is_ascii_digit() {
            p -= 2;
        } else if p - 4 >= first && color_code(line, p as usize - 4) == 5 {
            p -= 5;
        } else {
            // ^^ is one character
            p -= if at(p - 1) == b'^' && at(p) == b'^' { 2 } else { 1 };
            break;
        }
    }
    if p < first {
        return start;
    }
    // not into the middle of a character
    let (new, mut inside) = (p as usize + 1, 0);
    // SAFETY: the buffer ends with a 0
    unsafe { u8_charidx(line.as_ptr() as *const c_char, new, &mut inside) };
    new - inside
}

/// one character to the right
pub fn right(line: &Buffer, pos: usize) -> usize {
    if pos >= len_from(line, 0) {
        return pos;
    }
    pos + char_len(line, pos)
}

/// to the start of the next word
pub fn right_word(line: &Buffer, pos: usize) -> usize {
    let len = len_from(line, 0);
    if pos >= len {
        return pos;
    }
    let end = (pos + 1..len).find(|&i| separator(line[i])).unwrap_or(len);
    (end + 1..len).find(|&i| !separator(line[i])).unwrap_or(len)
}

/// one character to the right, ignoring color codes
pub fn right_visible(line: &Buffer, pos: usize) -> usize {
    if pos >= len_from(line, 0) {
        return pos;
    }
    let skip_codes = |mut p: usize| {
        loop {
            match color_code(line, p) {
                0 => return p,
                n => p += n,
            }
        }
    };
    let mut p = skip_codes(pos);
    if line[p] == b'^' && line[p + 1] == b'^' {
        p += 1; // ^^ is one character
    }
    skip_codes(p + char_len(line, p))
}

/// removes the character before the cursor
pub fn delete_before(line: &mut Buffer, start: usize, pos: usize) -> usize {
    if pos <= start {
        return pos;
    }
    let to = previous(line, start, pos);
    let n = len_from(line, pos) + 1;
    line.copy_within(pos..(pos + n).min(LINE), to);
    to
}

/// removes the character at the cursor
pub fn delete_at(line: &mut Buffer, pos: usize) {
    let len = len_from(line, 0);
    if pos < len {
        let next = pos + char_len(line, pos);
        // (the C moves as many bytes even where the buffer ends before that)
        line.copy_within(next..(next + len - pos).min(LINE), pos);
    }
}
