// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), VorteX, bones_was_here,
// David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_cmds.c (VM_strreplace, VM_strireplace) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! strreplace and strireplace. An empty search string matches everywhere, also behind the last character: the C then
//! copies the subject's terminator into the result and counts it, which is kept.

use super::{bytes, find_either, Out};
use core::ffi::c_char;

#[inline(always)]
fn replace(search: &[u8], replace: &[u8], subject: &[u8], out: &mut Out, first: [u8; 2], same: impl Fn(&[u8], &[u8]) -> bool) {
    if search.is_empty() {
        for c in subject.iter().chain(&[0]) {
            out.extend(replace);
            out.push(*c);
            if out.full() {
                break;
            }
        }
        return;
    }
    // `done`: copied up to here, `i`: searched up to here
    let (mut done, mut i) = (0, 0);
    if subject.len() >= search.len() {
        let starts = subject.len() - search.len() + 1;
        while i < starts {
            let Some(n) = find_either(&subject[i..starts], first[0], first[1]) else { break };
            i += n;
            if same(&subject[i + 1..i + search.len()], &search[1..]) {
                out.extend(&subject[done..i]);
                out.extend(replace);
                i += search.len();
                done = i;
                if out.full() {
                    return;
                }
            } else {
                i += 1;
            }
        }
    }
    out.extend(&subject[done..]);
}

/// Replaces every `search` in `subject`; the result is cut to `size`. Returns its length.
///
/// # Safety
/// The strings are NUL-terminated, `out` holds `size` > 0 bytes and does not overlap them.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_strreplace(search: *const c_char, with: *const c_char, subject: *const c_char, ignorecase: bool, out: *mut c_char, size: usize) -> usize {
    let mut o = Out::new(out, size);
    let s = bytes(search);
    let c = s.first().copied().unwrap_or(0);
    if ignorecase {
        // tolower() in the C locale, the only one the engine runs in
        replace(s, bytes(with), bytes(subject), &mut o, [c.to_ascii_lowercase(), c.to_ascii_uppercase()], |a, b| a.eq_ignore_ascii_case(b));
    } else {
        replace(s, bytes(with), bytes(subject), &mut o, [c, c], |a, b| a == b);
    }
    o.finish()
}
