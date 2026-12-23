// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), David Knapp (Cloudwalk),
// Dale Weiler (graphitemaster) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_edict.c of DarkPlaces; the original copyright and licence above carry over to
// this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Translations: .po files (gettext) replace the texts of string globals when a program is loaded.

use super::strings::{get_string, set_engine_string};
use super::types::*;
use core::ffi::{c_char, c_void};
use core::ptr::null_mut;
use std::collections::HashMap;

/// PRVM_PO_UnparseString: escapes a text for a .po file, up to `size` characters. An escape that doesn't fit is left
/// out, shorter ones after it may still fit.
pub fn unparse(out: &mut Vec<u8>, text: &[u8], mut size: usize) {
    for &c in text {
        let escaped = match c {
            7 => b'a',
            8 => b'b',
            b'\t' => b't',
            b'\r' => b'r',
            b'\n' => b'n',
            b'\\' | b'"' => c,
            _ => 0,
        };
        if escaped != 0 {
            if size >= 2 {
                out.extend_from_slice(&[b'\\', escaped]);
                size -= 2;
            }
        } else if c <= 0x1F {
            if size >= 4 {
                out.extend_from_slice(&[b'\\', b'0' + (c >> 6), b'0' + (c >> 3 & 7), b'0' + (c & 7)]);
                size -= 4;
            }
        } else if size >= 1 {
            out.push(c);
            size -= 1;
        }
    }
}

/// PRVM_PO_ParseString: undoes the escapes of one quoted piece, up to `size` characters or a zero
pub fn parse(out: &mut Vec<u8>, text: &[u8], size: usize) {
    let start = out.len();
    let mut i = 0;
    while i < text.len() && out.len() - start < size {
        let mut c = text[i];
        i += 1;
        if c == b'\\' {
            // a backslash at the end: the C continues behind the terminator, but what it finds doesn't count
            let Some(&e) = text.get(i) else { break };
            i += 1;
            c = match e {
                b'a' => 7,
                b'b' => 8,
                b't' => b'\t',
                b'r' => b'\r',
                b'n' => b'\n',
                b'0'..=b'7' => {
                    let mut v = e - b'0';
                    for _ in 0..2 {
                        match text.get(i) {
                            Some(&d @ b'0'..=b'7') => {
                                v = v << 3 | (d - b'0');
                                i += 1;
                            }
                            _ => break,
                        }
                    }
                    v
                }
                e => e,
            };
        }
        if c == 0 {
            break; // the rest would be cut off by the C's strlen
        }
        out.push(c);
    }
}

/// a translated text; it gets memory of the program when it is first used
struct Entry {
    text: Vec<u8>,
    memory: *mut c_char,
}

#[derive(Default)]
pub struct Po {
    entries: HashMap<Vec<u8>, Entry>,
}

fn line_after(p: &[u8]) -> Option<&[u8]> {
    p.iter().position(|&c| c == b'\n').map(|n| &p[n + 1..])
}

impl Po {
    /// adds the texts of a file; they win over those already there, and later ones over earlier ones
    pub fn add(&mut self, file: &[u8]) {
        let mut p = file;
        let mut key: Option<Vec<u8>> = None;
        while let Some(&c) = p.first() {
            if c == b'\r' || c == b'\n' {
                p = &p[1..];
                continue;
            }
            let is_key = p.starts_with(b"msgid \"");
            if !is_key && !p.starts_with(b"msgstr \"") {
                // a comment or something unknown
                match line_after(p) {
                    Some(rest) => p = rest,
                    None => break,
                }
                continue;
            }
            p = &p[if is_key { 6 } else { 7 }..];
            // the quoted pieces, one per line
            let mut decoded = Vec::new();
            while p.first() == Some(&b'"') {
                p = &p[1..];
                let Some(newline) = p.iter().position(|&c| c == b'\n') else { break };
                let end = if newline > 0 && p[newline - 1] == b'\r' { newline - 1 } else { newline };
                // Without a closing quote the rest is read as a new line. (When nothing at all follows the opening
                // quote, the C takes that for the closing one and copies -1 bytes.)
                if end == 0 || p[end - 1] != b'"' || end >= LINE {
                    break;
                }
                let room = LINE - decoded.len();
                parse(&mut decoded, &p[..end - 1], room);
                p = &p[newline + 1..];
            }
            if is_key {
                key = Some(decoded);
            } else if !decoded.is_empty() {
                // empty: not translated
                if let Some(key) = key.take() {
                    self.entries.insert(key, Entry { text: decoded, memory: null_mut() });
                }
            }
        }
    }

    pub fn get(&self, key: &[u8]) -> Option<&[u8]> {
        self.entries.get(key).map(|e| &e.text[..])
    }

    /// The translation in memory of the program. One address per entry, so globals with the same text get the same
    /// string number.
    unsafe fn lookup(&mut self, prog: *mut Prog, key: &[u8]) -> Option<*const c_char> {
        let e = self.entries.get_mut(key)?;
        if e.memory.is_null() {
            e.memory = alloc(prog, e.text.len() + 1) as *mut c_char;
            core::ptr::copy_nonoverlapping(e.text.as_ptr(), e.memory as *mut u8, e.text.len());
        }
        Some(e.memory)
    }
}

/// Calls `f` for every string global that is to be translated and not empty. All are (`all`) unless their name
/// starts with "notranslate_"; if any name starts with "dotranslate_", only those are.
unsafe fn translatable(prog: *mut Prog, mut all: bool, mut f: impl FnMut(*mut i32, &[u8])) {
    let n = (*prog).numglobaldefs.max(0) as usize;
    let strings = (0..n).map(|i| &*(*prog).globaldefs.add(i)).filter(|d| d.type_ & !DEF_SAVEGLOBAL == EV_STRING);
    all = all && !strings.clone().any(|d| text(get_string(prog, d.s_name)).starts_with(b"dotranslate_"));
    for d in strings {
        let name = text(get_string(prog, d.s_name));
        if if all { name.starts_with(b"notranslate_") } else { !name.starts_with(b"dotranslate_") } {
            continue;
        }
        let val = (*prog).globals.ip.add(d.ofs as usize);
        let value = text(get_string(prog, *val));
        if !value.is_empty() {
            f(val, value);
        }
    }
}

/// Adds a .po file to `po`, which is made if NULL.
///
/// # Safety
/// `po` is NULL or from here, `file` is terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_po_add(po: *mut Po, file: *const c_char) -> *mut Po {
    let po = if po.is_null() { Box::into_raw(Box::default()) } else { po };
    (*po).add(text(file));
    po
}

/// Translates the string globals and frees `po`.
///
/// # Safety
/// `prog` is loaded, `po` is from `xrs_progs_po_add`.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_po_translate(prog: *mut Prog, po: *mut Po, all: bool) {
    let mut po = Box::from_raw(po);
    translatable(prog, all, |val, value| {
        if let Some(s) = po.lookup(prog, value) {
            *val = set_engine_string(prog, s);
        }
    });
}

/// Writes the texts to be translated as a template (prvm_language dump).
///
/// # Safety
/// `prog` is loaded, `file` is an open qfile_t.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_po_dump(prog: *mut Prog, file: *mut c_void, all: bool) {
    let mut out = Vec::new();
    translatable(prog, all, |_, value| {
        out.extend_from_slice(b"msgid \"");
        unparse(&mut out, value, LINE);
        out.extend_from_slice(b"\"\nmsgstr \"\"\n\n");
    });
    (env().write)(file, out.as_ptr() as *const c_void, out.len());
}
