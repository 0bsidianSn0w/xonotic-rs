// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2003-2006 Mathieu Olivier
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/filematch.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Wildcards (matchpattern, matchpattern_with_separator): `?` is one character, `*` any number (or at least one),
//! neither matches a separator.
//!
//! The C tries the rest of the pattern recursively at every place a `*` could end, so each further `*` multiplies
//! the time. Going back to the last `*` only is enough: `*` matches any run without separators, so if the text
//! between two `*` matched as early as it can, a later match there can't help, the second `*` takes up the
//! difference. (That needs a separator in the text to be matched only by itself. It would not hold for a letter as
//! separator together with `caseinsensitive`; the engine only uses "/\\:", "\n", " " and no separators.)

use core::ffi::{c_char, CStr};

/// text that reads as 0 from its end on
pub(crate) trait Text {
    /// # Safety
    /// `i` is at most the index of the first 0.
    unsafe fn at(&self, i: usize) -> u8;
}

impl Text for &[u8] {
    #[inline]
    unsafe fn at(&self, i: usize) -> u8 {
        self.get(i).copied().unwrap_or(0)
    }
}

/// a C string, so nobody has to know its length
struct CText(*const u8);
impl Text for CText {
    #[inline]
    unsafe fn at(&self, i: usize) -> u8 {
        *self.0.add(i)
    }
}

/// matchpattern_with_separator
#[inline]
pub(crate) fn matches(text: impl Text, pattern: impl Text, caseinsensitive: bool, separator: impl Fn(u8) -> bool, least_one: bool) -> bool {
    let (mut t, mut p) = (0, 0);
    // after the last *: the pattern behind it, and where the text matched by it ends
    let mut star: Option<(usize, usize)> = None;
    // no index goes past a 0: each only advances over a character that isn't 0
    unsafe {
        // the text before the first wildcard: most calls end here, at once
        loop {
            let (c, pc) = (text.at(t), pattern.at(p));
            if matches!(pc, b'?' | b'*') {
                break;
            }
            if c != pc && !(caseinsensitive && c.eq_ignore_ascii_case(&pc)) {
                return false;
            }
            if pc == 0 {
                return true;
            }
            t += 1;
            p += 1;
        }
        loop {
            let (c, pc) = (text.at(t), pattern.at(p));
            let free = c != 0 && (!(matches!(pc, b'?' | b'*')) || !separator(c));
            let ok = match pc {
                0 if c == 0 => return true,
                0 => false,
                b'?' => {
                    t += free as usize;
                    p += free as usize;
                    free
                }
                b'*' if least_one && !free => false,
                b'*' => {
                    t += least_one as usize;
                    p += 1;
                    star = Some((p, t));
                    true
                }
                _ if c == pc || (caseinsensitive && c.eq_ignore_ascii_case(&pc)) => {
                    t += 1;
                    p += 1;
                    true
                }
                _ => false,
            };
            if !ok {
                // let the last * match one more
                let Some((after, end)) = star else { return false };
                let c = text.at(end);
                if c == 0 || separator(c) {
                    return false;
                }
                star = Some((after, end + 1));
                p = after;
                t = end + 1;
            }
        }
    }
}

#[inline]
pub(crate) fn is_path_separator(c: u8) -> bool {
    matches!(c, b'/' | b'\\' | b':')
}

/// matchpattern, ignoring case
#[inline]
pub(crate) fn matches_path(text: &[u8], pattern: &[u8]) -> bool {
    matches(text, pattern, true, is_path_separator, false)
}

/// matchpattern
///
/// # Safety
/// Both strings NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_matchpattern(text: *const c_char, pattern: *const c_char, caseinsensitive: bool) -> bool {
    matches(CText(text as _), CText(pattern as _), caseinsensitive, is_path_separator, false)
}

/// matchpattern_with_separator
///
/// # Safety
/// All strings NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_matchpattern_with_separator(text: *const c_char, pattern: *const c_char, caseinsensitive: bool, separators: *const c_char, least_one: bool) -> bool {
    let (text, pattern) = (CText(text as _), CText(pattern as _));
    if *separators == 0 {
        return matches(text, pattern, caseinsensitive, |_| false, least_one);
    }
    let separators = CStr::from_ptr(separators).to_bytes();
    matches(text, pattern, caseinsensitive, |c| separators.contains(&c), least_one)
}
