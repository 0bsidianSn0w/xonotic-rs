// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), VorteX, bones_was_here,
// David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_cmds.c (VM_buf_sort, VM_buf_implode, VM_bufstr_find, VM_matchpattern) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! String buffers: arrays of strings, null where a slot is empty. The C allocates and frees them; here are the
//! functions that look at all strings of one.

use super::{bytes, libc, xrs_vmstr_truncated};
use core::ffi::{c_char, c_int, c_void};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

extern "C" {
    /// filematch.c
    fn matchpattern_with_separator(s: *const c_char, pattern: *const c_char, caseinsensitive: c_int, separators: *const c_char, wildcard_least_one: bool) -> c_int;
}

/// how many characters the sort compares (qsort has no parameter for it)
static SORT_LENGTH: AtomicUsize = AtomicUsize::new(0);

/// strncmp, with the first character compared here: it mostly decides
#[inline]
unsafe fn compare(a: *const c_char, b: *const c_char) -> c_int {
    let (x, y) = (*a as u8, *b as u8);
    if x != y {
        return x as c_int - y as c_int;
    }
    libc::strncmp(a, b, SORT_LENGTH.load(Relaxed))
}

/// Empty strings go last. Of two empty ones each is "greater": the order then depends on the sorting algorithm,
/// which is why this uses the C library's qsort as the C does.
#[inline]
unsafe fn order(a: *const c_void, b: *const c_void, down: bool) -> c_int {
    let (a, b) = (*(a as *const *const c_char), *(b as *const *const c_char));
    if a.is_null() || *a == 0 {
        1
    } else if b.is_null() || *b == 0 {
        -1
    } else if down {
        compare(b, a)
    } else {
        compare(a, b)
    }
}
unsafe extern "C" fn order_up(a: *const c_void, b: *const c_void) -> c_int {
    order(a, b, false)
}
unsafe extern "C" fn order_down(a: *const c_void, b: *const c_void) -> c_int {
    order(a, b, true)
}

/// buf_sort: by the first `length` characters (0: all of them).
///
/// # Safety
/// `strings` holds `num` strings, NUL-terminated or null.
#[no_mangle]
pub unsafe extern "C" fn xrs_bufstr_sort(strings: *mut *mut c_char, num: c_int, length: c_int, backward: bool) {
    // a negative length is a huge size_t in the C
    SORT_LENGTH.store(if length == 0 { 0x7fffffff } else { length as isize as usize }, Relaxed);
    libc::qsort(strings as *mut c_void, num as usize, core::mem::size_of::<*mut c_char>(), if backward { order_down } else { order_up });
}

/// buf_implode: all strings with `sep` in front of each (also of the first, unless slot 0 is empty and skipped as all
/// empty slots are). Ends before the first string that would not fit; the separator of slot 0 is not counted for
/// that, so with it the last string can be cut, with a warning. Returns the length.
///
/// # Safety
/// `strings` holds `num` strings, NUL-terminated or null; `sep` is NUL-terminated; `out` holds `size` > 0 bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_bufstr_implode(strings: *const *const c_char, num: c_int, sep: *const c_char, out: *mut c_char, size: usize) -> usize {
    let sep = bytes(sep);
    let (mut counted, mut len) = (0, 0);
    let mut append = |s: &[u8]| {
        let left = size - len;
        let n = s.len().min(left - 1);
        core::ptr::copy_nonoverlapping(s.as_ptr(), out.add(len) as *mut u8, n);
        *out.add(len + n) = 0;
        if n < s.len() {
            xrs_vmstr_truncated(c"VM_buf_implode".as_ptr(), left, out.add(len));
        }
        len += n;
        len
    };
    let mut total = append(b"");
    for i in 0..num as usize {
        let s = *strings.add(i);
        if s.is_null() {
            continue;
        }
        let s = bytes(s);
        counted += s.len() + if i > 0 { sep.len() } else { 0 };
        if counted >= size - 1 {
            break;
        }
        append(sep);
        total = append(s);
    }
    total
}

/// MATCH_* of prvm_cmds.c (which checks them)
const AUTO: c_int = 0;
const WHOLE: c_int = 1;
const LEFT: c_int = 2;
const RIGHT: c_int = 3;
const MIDDLE: c_int = 4;
const PATTERN: c_int = 5;

/// what `AUTO` means for a pattern, and how many of its characters to skip. The C also means to recognize "some*"
/// and "*some*", but its tests for a star at the end never are true, so these are matched as patterns.
fn detect(pattern: &[u8]) -> (c_int, usize) {
    if pattern.contains(&b'?') {
        return (PATTERN, 0);
    }
    match pattern.iter().position(|&c| c == b'*') {
        None => (WHOLE, 0),
        Some(0) if !pattern[1..].contains(&b'*') => (RIGHT, 1),
        Some(_) => (PATTERN, 0),
    }
}

struct Rule {
    rule: c_int,
    pattern: *const c_char,
    len: usize,
}

impl Rule {
    unsafe fn new(pattern: *const c_char, mut rule: c_int) -> Rule {
        let b = bytes(pattern);
        let mut skip = 0;
        if rule == AUTO {
            (rule, skip) = detect(b);
        }
        Rule { rule, pattern: pattern.add(skip), len: b.len() - skip }
    }
    #[inline(always)]
    unsafe fn matches(&self, rule: c_int, s: *const c_char) -> bool {
        match rule {
            WHOLE => libc::strncmp(s, self.pattern, super::MAX_INPUTLINE) == 0,
            LEFT => libc::strncmp(s, self.pattern, self.len) == 0,
            RIGHT => {
                // only the first occurrence counts, as in the C
                let hit = libc::strstr(s, self.pattern);
                !hit.is_null() && *hit.add(self.len) == 0
            }
            MIDDLE => !libc::strstr(s, self.pattern).is_null(),
            _ => matchpattern_with_separator(s, self.pattern, 0, c"".as_ptr(), false) != 0,
        }
    }
    unsafe fn search<const RULE: c_int>(&self, strings: *const *const c_char, num: c_int, mut i: c_int, step: c_int) -> c_int {
        while i < num {
            let s = *strings.add(i as usize);
            if !s.is_null() && self.matches(RULE, s) {
                return i;
            }
            let Some(next) = i.checked_add(step) else { break };
            i = next;
        }
        -1
    }
}

/// bufstr_find: the index of the first string that matches, looking at every `step`th from `start` on, or -1. The C
/// reads in front of the array for a negative index and never returns for a `step` of 0 without a match; here
/// negative slots are empty, and a search that can't get anywhere ends.
///
/// # Safety
/// `strings` holds `num` strings, NUL-terminated or null; `pattern` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_bufstr_find(strings: *const *const c_char, num: c_int, pattern: *const c_char, rule: c_int, start: c_int, step: c_int) -> c_int {
    let rule = Rule::new(pattern, rule);
    let mut i = start;
    if i >= 0 && step > 0 {
        // the usual case: a loop for each rule
        return match rule.rule {
            WHOLE => rule.search::<WHOLE>(strings, num, start, step),
            LEFT => rule.search::<LEFT>(strings, num, start, step),
            RIGHT => rule.search::<RIGHT>(strings, num, start, step),
            MIDDLE => rule.search::<MIDDLE>(strings, num, start, step),
            _ => rule.search::<PATTERN>(strings, num, start, step),
        };
    }
    while i < num {
        if i >= 0 {
            let s = *strings.add(i as usize);
            if !s.is_null() && rule.matches(rule.rule, s) {
                return i;
            }
        }
        if step == 0 || (step < 0 && i < 0) {
            break;
        }
        let Some(next) = i.checked_add(step) else { break };
        i = next;
    }
    -1
}

/// matchpattern: does `s`, without its first `skip` characters, match? At least one character stays of a string that
/// has any (the C reads behind the end of an empty one).
///
/// # Safety
/// Both strings are NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_matchpattern(s: *const c_char, pattern: *const c_char, rule: c_int, skip: u32) -> bool {
    let skip = if skip == 0 { 0 } else { (skip as usize).min(libc::strlen(s).saturating_sub(1)) };
    let rule = Rule::new(pattern, rule);
    rule.matches(rule.rule, s.add(skip))
}
