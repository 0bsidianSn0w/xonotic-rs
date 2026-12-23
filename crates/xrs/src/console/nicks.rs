// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Blub\0, David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/console.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Completion of player names (Nicks_*). Names are compared without their color codes and with the graphical font as
//! ASCII; several matches are cut to what they have in common.

use super::hex3;
use super::sanitize::xrs_con_sanitize;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int};
use core::ptr::{addr_of, addr_of_mut, copy_nonoverlapping};

/// MAX_SCOREBOARD of a normal build
const PLAYERS: usize = 255;
/// MAX_SCOREBOARDNAME
pub const NAME: usize = 128;

// con_nickcompletion_flags
const ADD_COLOR: c_int = 1;
const ADD_QUOTE: c_int = 2;
const FORCE_COLOR: c_int = 4;
const ALPHANUMERICS_ONLY: c_int = 8;
const NO_SPACES: c_int = 16;

/// What the last completion found. Main thread only. A completion can read behind the end of a cut name, into what
/// earlier ones left there, so the arrays are laid out and written as the C's.
struct Found {
    /// with colors
    names: [[u8; NAME]; PLAYERS],
    /// without, for completion when there are other matches
    plain: [[u8; NAME]; PLAYERS],
    /// where the word being completed starts in the match: a name with spaces can match from an earlier word on
    offset: [c_int; PLAYERS],
    /// where the first match starts in the line
    matchpos: usize,
}
static mut FOUND: Found = Found { names: [[0; NAME]; PLAYERS], plain: [[0; NAME]; PLAYERS], offset: [0; PLAYERS], matchpos: 0 };

/// length of the string at the start of a name buffer
fn strlen(s: &[u8; NAME]) -> usize {
    s.iter().position(|c| *c == 0).unwrap_or(NAME - 1)
}

/// Is `c` a character that counts, when only letters and digits do? Spaces do too, unless NO_SPACES.
fn counts(c: u8, flags: c_int) -> bool {
    c.is_ascii_alphanumeric() || (c == b' ' && flags & NO_SPACES == 0)
}

/// Nicks_strncasecmp: whether the typed text `a` is the start of the name `b`, where characters that don't count are
/// skipped in `b` if `a` doesn't have them
fn matches(a: &[u8], b: &[u8], flags: c_int) -> bool {
    let mut k = 0;
    for &ca in a {
        loop {
            let Some(&cb) = b.get(k) else { return false };
            k += 1;
            if ca.eq_ignore_ascii_case(&cb) {
                break;
            }
            let skip = if flags & ALPHANUMERICS_ONLY != 0 { counts(ca, flags) && !counts(cb, flags) } else { flags & NO_SPACES != 0 && ca != b' ' && cb == b' ' };
            if !skip {
                return false;
            }
        }
    }
    true
}

/// Nicks_CompleteCountPossible: finds the players whose name continues the text in front of the cursor, which is at
/// `pos`; the word there starts at `word`. A name may match from any word on. Returns how many there are.
///
/// # Safety
/// `line` holds `pos` characters, `players` has `count` records of `stride` bytes that start with the name.
#[no_mangle]
pub unsafe extern "C" fn xrs_nicks_count(line: *const c_char, pos: c_int, word: c_int, is_console: bool, players: *const c_char, stride: usize, count: c_int, flags: c_int) -> c_int {
    let f = addr_of_mut!(FOUND);
    let line = core::slice::from_raw_parts(line as *const u8, pos.max(0) as usize);
    if line.first().is_none_or(|c| *c == 0) {
        return 0;
    }
    let mut n = 0;
    for i in 0..count.max(0) as usize {
        let name = players.add(i * stride);
        if *name == 0 {
            continue;
        }
        let mut plain = [0 as c_char; NAME];
        xrs_con_sanitize(name, plain.as_mut_ptr());
        let plain = bytes(plain.as_ptr());
        if plain.is_empty() {
            continue;
        }
        // the earliest match; the console's line starts with its prompt
        let first = is_console as usize;
        let starts = |s: usize| s == first || matches!(line[s - 1], b' ' | b';' | b'"' | b'\'');
        let Some(at) = (first..line.len()).find(|&s| starts(s) && matches(&line[s..], plain, flags)) else { continue };
        if n >= PLAYERS {
            break;
        }
        copy_nonoverlapping(name, addr_of_mut!((*f).names[n]) as *mut c_char, bytes(name).len().min(NAME - 1) + 1);
        (*f).names[n][NAME - 1] = 0;
        copy_nonoverlapping(plain.as_ptr(), addr_of_mut!((*f).plain[n]) as *mut u8, plain.len() + 1);
        if n == 0 {
            (*f).matchpos = at;
        }
        (*f).offset[n] = word - at as c_int;
        n += 1;
    }
    n as c_int
}

/// name `i` of the last count, with its colors
///
/// # Safety
/// 0 <= i < the count.
#[no_mangle]
pub unsafe extern "C" fn xrs_nicks_name(i: c_int) -> *const c_char {
    addr_of!((*addr_of!(FOUND)).names[i as usize]) as *const c_char
}

/// how name `i` continues the word in front of the cursor, starting with that word
///
/// # Safety
/// As `xrs_nicks_name`.
#[no_mangle]
pub unsafe extern "C" fn xrs_nicks_match(i: c_int) -> *const c_char {
    let f = addr_of!(FOUND);
    (addr_of!((*f).plain[i as usize]) as *const c_char).wrapping_offset((*f).offset[i as usize] as isize)
}

/// the bytes from the first match (`xrs_nicks_match(0)`) to the end of the names, to complete from
pub(super) unsafe fn completion<'a>() -> &'a [u8] {
    let f = addr_of!(FOUND);
    let all = core::slice::from_raw_parts(addr_of!((*f).plain) as *const u8, NAME * PLAYERS);
    all.get((*f).offset[0].max(0) as usize..).unwrap_or(&[])
}

/// offset, name with colors, and position in the line of the first match
pub(super) unsafe fn first<'a>() -> (c_int, &'a [u8], usize) {
    let f = addr_of!(FOUND);
    ((*f).offset[0], bytes(addr_of!((*f).names[0]) as *const c_char), (*f).matchpos)
}

/// Nicks_CutMatchesNormal: cuts the first name to what all have in common. If one has nothing in common with it, only
/// the names after that one decide (the C's counter wraps around).
fn cut_common(plain: &mut [[u8; NAME]]) {
    let (one, others) = plain.split_first_mut().unwrap();
    let mut c = (strlen(one) as u32).wrapping_sub(1);
    for other in others {
        c = c.min((strlen(other) as u32).wrapping_sub(1));
        let n = c.wrapping_add(1) as usize;
        if let Some(l) = one.iter().zip(other.iter()).take(n).position(|(a, b)| !a.eq_ignore_ascii_case(b)) {
            c = (l as u32).wrapping_sub(1);
        }
    }
    one[(c.wrapping_add(1) as usize).min(NAME - 1)] = 0;
}

/// Nicks_CutMatchesAlphaNumeric and Nicks_CutMatchesNoSpaces: the same, comparing only the characters that `keep`
fn cut_kept(plain: &mut [[u8; NAME]], keep: impl Fn(u8) -> bool) {
    let mut common = [0u8; NAME];
    let mut len = 0;
    for &c in &plain[0][..strlen(&plain[0])] {
        if keep(c) {
            common[len] = c;
            len += 1;
        }
    }
    for other in &plain[1..] {
        let mut b = other[..strlen(other)].iter();
        let mut a = 0;
        while a < len {
            match b.next() {
                Some(cb) if cb.eq_ignore_ascii_case(&common[a]) => a += 1,
                Some(&cb) if !keep(cb) => {}
                _ => len = a,
            }
        }
    }
    cut_common(plain);
    // the plain cut has the characters that were left out as well, so it is used if it is as long
    let one = &mut plain[0];
    let clean = one[..strlen(one)].iter().filter(|c| c.is_ascii_alphanumeric() || **c == b' ').count();
    if clean < len {
        one[..len].copy_from_slice(&common[..len]);
        one[len] = 0;
    }
}

/// Nicks_CutMatches: cuts the first of `count` matches to what they have in common
///
/// # Safety
/// `count` is what `xrs_nicks_count` returned.
#[no_mangle]
pub unsafe extern "C" fn xrs_nicks_cut(count: c_int, flags: c_int) {
    let plain = &mut *addr_of_mut!((*addr_of_mut!(FOUND)).plain);
    let plain = &mut plain[..(count.max(0) as usize).min(PLAYERS)];
    if plain.is_empty() {
    } else if flags & ALPHANUMERICS_ONLY != 0 {
        // without spaces an 'a' counts in their place, which it does anyway
        cut_kept(plain, |c| counts(c, flags));
    } else if flags & NO_SPACES != 0 {
        cut_kept(plain, |c| c != b' ');
    } else {
        cut_common(plain);
    }
}

/// Nicks_AddLastColor: closes a quote in front of the name at `matchpos`, or puts the color that was used before the
/// name behind it, at `pos`. Returns the new end.
pub(super) fn add_last_color(line: &mut [u8], mut pos: usize, matchpos: usize, flags: c_int) -> usize {
    let put = |line: &mut [u8], pos: &mut usize, s: &[u8]| {
        if let Some(to) = line.get_mut(*pos..*pos + s.len()) {
            to.copy_from_slice(s);
            *pos += s.len();
        }
    };
    // a name at the very start has no quote before it (the C looks at the byte before its buffer)
    let quote = flags & ADD_QUOTE != 0 && matchpos > 0 && line.get(matchpos - 1) == Some(&b'"');
    if quote {
        put(line, &mut pos, b"\"");
    }
    if (!quote && flags & ADD_COLOR != 0) || flags & FORCE_COLOR != 0 {
        let mut color = [b'^', b'7', 0, 0, 0];
        let mut len = 2;
        for m in (0..matchpos.min(line.len())).rev() {
            let n = super::sanitize::color_code(&line[m..]);
            if n != 0 {
                color[..n].copy_from_slice(&line[m..m + n]);
                len = n;
                break;
            }
        }
        if !quote {
            // the name's own last color goes
            if pos >= 2 && line[pos - 2] == b'^' && line[pos - 1].is_ascii_digit() {
                pos -= 2;
            } else if pos >= 5 && line[pos - 5] == b'^' && line[pos - 4] == b'x' && hex3(&line[pos - 3..pos]) {
                pos -= 5;
            }
        }
        put(line, &mut pos, &color[..len]);
    }
    pos
}
