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

//! Entities, globals and fields for the console.

use super::engine::*;
use crate::fsys::pattern::xrs_matchpattern;
use crate::progs::find::xrs_progs_globalatofs;
use crate::progs::value::xrs_progs_valuestring;
use core::ffi::{c_char, c_int};

/// Lines of a table, printed about 8 KB at a time. One line is far shorter than the other half of the buffer.
struct Table {
    buf: Buf<LINE>,
    len: usize,
}

impl Table {
    fn new() -> Table {
        Table { buf: Buf::new(), len: 0 }
    }
    fn push(&mut self, text: &[u8]) {
        let n = text.len().min(LINE - 1 - self.len);
        // SAFETY: n more bytes and a terminator fit
        unsafe {
            let end = self.buf.ptr().add(self.len);
            core::ptr::copy_nonoverlapping(text.as_ptr() as *const c_char, end, n);
            *end.add(n) = 0;
        }
        self.len += n;
    }
    /// text cut to 256 characters and "...", then spaces up to `width`
    fn column(&mut self, text: &[u8], width: usize) {
        let from = self.len;
        self.push(&text[..text.len().min(256)]);
        if text.len() > 256 {
            self.push(b"...");
        }
        while self.len - from < width {
            self.push(b" ");
        }
    }
    fn end_line(&mut self) {
        self.push(b"\n");
        if self.len >= LINE / 2 {
            self.print();
        }
    }
    fn print(&mut self) {
        if self.len > 0 {
            // SAFETY: terminated by push
            unsafe { (env().print)(self.buf.ptr()) };
            self.len = 0;
        }
    }
}

/// is any word of a value not 0?
#[inline]
unsafe fn is_set(ed: *const Edict, def: &Def) -> bool {
    let val = (*ed).fields.ip.add(def.ofs as usize);
    (0..type_size(def.type_ & !DEF_SAVEGLOBAL)).any(|i| *val.add(i) != 0)
}

unsafe fn fielddefs<'a>(prog: *const Prog) -> &'a [Def] {
    match (*prog).numfielddefs {
        n if n > 0 => core::slice::from_raw_parts((*prog).fielddefs, n as usize),
        _ => &[],
    }
}

/// PRVM_ED_Print: the fields of an entity that are not 0, and whose name matches the wildcard if there is one
///
/// # Safety
/// `ed` is an entity of the loaded program `prog`, `wildcard` NULL or terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_printedict(prog: *mut Prog, ed: *const Edict, wildcard: *const c_char) {
    if (*ed).free {
        say!(c"%s: FREE\n", (*prog).name);
        return;
    }
    let mut table = Table::new();
    let mut value = Buf::<LINE>::new();
    print_to!(value, c"\n%s EDICT %i:\n", (*prog).name, num_for(prog, ed));
    table.push(text(value.ptr()));
    // the first def is a dummy
    for def in fielddefs(prog).iter().skip(1) {
        let name = get_string(prog, def.s_name);
        if is_component(text(name)) || !wildcard.is_null() && !xrs_matchpattern(name, wildcard, true) || !is_set(ed, def) {
            continue;
        }
        table.column(text(name), 14);
        table.push(b" ");
        xrs_progs_valuestring(prog, def.type_, (*ed).fields.ip.add(def.ofs as usize), value.ptr(), LINE);
        table.column(text(value.ptr()), 0);
        table.end_line();
    }
    table.print();
}

/// PRVM_GlobalString, PRVM_GlobalStringNoContents: the name of a global, and its value
///
/// # Safety
/// `prog` is loaded, `ofs` a global of it, `line` has `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_globalstring(prog: *mut Prog, ofs: c_int, contents: bool, line: *mut c_char, size: usize) {
    let print = progs_env().snprintf;
    let def = xrs_progs_globalatofs(prog, ofs as u32);
    if def.is_null() {
        print(line, size, c"GLOBAL%i".as_ptr(), ofs);
    } else if contents {
        let mut value = Buf::<LINE>::new();
        xrs_progs_valuestring(prog, (*def).type_, (*prog).globals.ip.add(ofs as usize), value.ptr(), LINE);
        print(line, size, c"%s (=%s)".as_ptr(), get_string(prog, (*def).s_name), value.ptr());
    } else {
        print(line, size, c"%s".as_ptr(), get_string(prog, (*def).s_name));
    }
}

/// prvm_fields: in how many entities each field is not 0
pub unsafe fn print_fields(prog: *mut Prog) {
    // PRVM_Fields_f skips more names than PRVM_ED_Print: all that end with _ and any character
    let skipped = |def: &Def| matches!(text(get_string(prog, def.s_name)), [.., b'_', _]);
    let edicts = core::slice::from_raw_parts((*prog).edicts, (*prog).max_edicts as usize);
    let mut table = Table::new();
    let (mut used, mut words) = (0, 0);
    for (i, def) in fielddefs(prog).iter().enumerate() {
        if skipped(def) {
            continue;
        }
        let ty = def.type_ & !DEF_SAVEGLOBAL;
        // the first def is a dummy
        let count = if i == 0 { 0 } else { edicts.iter().filter(|ed| !ed.free && is_set(*ed, def)).count() };
        const TYPES: [&[u8]; 8] = [b"void     ", b"string   ", b"float    ", b"vector   ", b"entity   ", b"field    ", b"function ", b"pointer  "];
        let mut buf = Buf::<64>::new();
        match TYPES.get(ty as usize) {
            Some(t) => table.push(t),
            None => {
                print_to!(buf, c"bad type %i ", ty);
                table.push(text(buf.ptr()));
            }
        }
        table.column(text(get_string(prog, def.s_name)), 25);
        print_to!(buf, c"%5d", count as c_int);
        table.push(text(buf.ptr()));
        table.end_line();
        if count > 0 {
            used += 1;
            words += type_size(ty) as c_int;
        }
    }
    // The C loses what is left in its buffer here, up to 8 KB of lines.
    let (fields, max) = ((*prog).entityfields, (*prog).max_edicts);
    say!(
        c"%s: %i entity fields (%i in use), totalling %i bytes per edict (%i in use), %i edicts allocated, %i bytes total spent on edict fields (%i needed)\n",
        (*prog).name,
        fields,
        used as c_int,
        fields.wrapping_mul(4),
        words * 4,
        max,
        fields.wrapping_mul(4).wrapping_mul(max),
        (words * 4).wrapping_mul(max)
    );
}

/// prvm_globals: the names of all globals, or of those a wildcard matches
pub unsafe fn print_globals(prog: *mut Prog, wildcard: *const c_char) {
    say!(c"%s :", (*prog).name);
    let mut culled = 0;
    for i in 0..(*prog).numglobaldefs.max(0) as usize {
        let name = get_string(prog, (*(*prog).globaldefs.add(i)).s_name);
        if !wildcard.is_null() && !xrs_matchpattern(name, wildcard, true) {
            culled += 1;
        } else {
            say!(c"%s\n", name);
        }
    }
    say!(c"%i global variables, %i culled, totalling %i bytes\n", (*prog).numglobals, culled as c_int, (*prog).numglobals.wrapping_mul(4));
}
