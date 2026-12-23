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

//! Values to text: console output and savegames.

use super::find::xrs_progs_fieldatofs;
use super::strings::get_string;
use super::types::*;
use crate::sys;
use core::ffi::{c_char, c_int, c_uint, c_void};
use core::mem::MaybeUninit;
use core::ptr::null;

/// PRVM_ValueString: writes a value the way the console shows it
///
/// # Safety
/// `prog` is loaded, `val` is a value of this type, `line` has `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_valuestring(prog: *mut Prog, type_: c_uint, val: *const i32, line: *mut c_char, size: usize) -> *mut c_char {
    if size == 0 {
        return line;
    }
    let print = env().snprintf;
    let type_ = type_ & !DEF_SAVEGLOBAL;
    let f = val as *const f32;
    match type_ {
        EV_STRING => {
            strlcpy(c"PRVM_ValueString", line!(), line, get_string(prog, *val), size);
        }
        EV_ENTITY if *val < 0 || *val >= (*prog).max_edicts => {
            print(line, size, c"entity %i (invalid!)".as_ptr(), *val);
        }
        EV_ENTITY => {
            print(line, size, c"entity %i".as_ptr(), *val);
        }
        EV_FUNCTION if (*val as u32) < (*prog).progs_numfunctions as u32 => {
            print(line, size, c"%s()".as_ptr(), get_string(prog, (*(*prog).functions.add(*val as usize)).s_name));
        }
        EV_FUNCTION => {
            print(line, size, c"function %i() (invalid!)".as_ptr(), *val);
        }
        EV_FIELD => {
            let def = xrs_progs_fieldatofs(prog, *val as u32);
            if def.is_null() {
                print(line, size, c"field %i (invalid!)".as_ptr(), *val);
            } else {
                print(line, size, c".%s".as_ptr(), get_string(prog, (*def).s_name));
            }
        }
        EV_VOID => {
            print(line, size, c"void".as_ptr());
        }
        EV_FLOAT => {
            print(line, size, c"%.9g".as_ptr(), *f as f64);
        }
        EV_VECTOR => {
            print(line, size, c"'%.9g %.9g %.9g'".as_ptr(), *f as f64, *f.add(1) as f64, *f.add(2) as f64);
        }
        EV_POINTER => {
            print(line, size, c"pointer".as_ptr());
        }
        _ => {
            print(line, size, c"bad type %i".as_ptr(), type_);
        }
    }
    line
}

/// writes a string with \n, \r, \\ and \" escaped, up to size - 2 characters or one more
unsafe fn escape(mut s: *const c_char, line: *mut u8, size: usize) {
    let mut i = 0;
    while i + 2 < size && *s != 0 {
        let c = *s as u8;
        let escaped = match c {
            b'\n' => b'n',
            b'\r' => b'r',
            b'\\' | b'"' => c,
            _ => 0,
        };
        if escaped != 0 {
            *line.add(i) = b'\\';
            *line.add(i + 1) = escaped;
            i += 2;
        } else {
            *line.add(i) = c;
            i += 1;
        }
        s = s.add(1);
    }
    *line.add(i) = 0;
}

/// PRVM_UglyValueString: writes a value the way savegames have it
///
/// # Safety
/// As `xrs_progs_valuestring`.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_uglyvaluestring(prog: *mut Prog, type_: c_uint, val: *const i32, line: *mut c_char, size: usize) -> *mut c_char {
    if size == 0 {
        return line;
    }
    let print = env().snprintf;
    let type_ = type_ & !DEF_SAVEGLOBAL;
    let f = val as *const f32;
    match type_ {
        EV_STRING => escape(get_string(prog, *val), line as *mut u8, size),
        EV_ENTITY => {
            print(line, size, c"%i".as_ptr(), *val);
        }
        EV_FUNCTION if (*val as u32) < (*prog).progs_numfunctions as u32 => {
            strlcpy(c"PRVM_UglyValueString", line!(), line, get_string(prog, (*(*prog).functions.add(*val as usize)).s_name), size);
        }
        EV_FUNCTION => {
            print(line, size, c"bad function %i (invalid!)".as_ptr(), *val);
        }
        EV_FIELD => {
            let def = xrs_progs_fieldatofs(prog, *val as u32);
            if def.is_null() {
                print(line, size, c"field %i(invalid!)".as_ptr(), *val);
            } else {
                print(line, size, c".%s".as_ptr(), get_string(prog, (*def).s_name));
            }
        }
        EV_VOID => {
            print(line, size, c"void".as_ptr());
        }
        EV_FLOAT => {
            print(line, size, c"%.9g".as_ptr(), *f as f64);
        }
        EV_VECTOR => {
            print(line, size, c"%.9g %.9g %.9g".as_ptr(), *f as f64, *f.add(1) as f64, *f.add(2) as f64);
        }
        _ => {
            print(line, size, c"bad type %i".as_ptr(), type_);
        }
    }
    line
}

/// Collects the text of an entity or of the globals, to write it with one system call instead of three per value.
struct Text {
    out: Vec<u8>,
    value: MaybeUninit<[c_char; LINE]>,
}

impl Text {
    fn new() -> Text {
        Text { out: Vec::with_capacity(LINE), value: MaybeUninit::uninit() }
    }

    /// "name" "value"
    unsafe fn pair(&mut self, prog: *mut Prog, name: *const c_char, type_: u32, val: *const i32, state: impl FnOnce(*mut c_char, usize)) {
        self.out.push(b'"');
        self.out.extend_from_slice(text(name));
        self.out.extend_from_slice(b"\" \"");
        // the state is for backtraces, which only a warning about a string can cause here
        let mut statestring = [0 as c_char; 1024];
        if (*env().stringdebug).integer != 0 {
            state(statestring.as_mut_ptr(), statestring.len());
            (*prog).statestring = statestring.as_ptr();
        }
        let line = self.value.as_mut_ptr() as *mut c_char;
        xrs_progs_uglyvaluestring(prog, type_, val, line, LINE);
        (*prog).statestring = null();
        self.out.extend_from_slice(text(line));
        self.out.extend_from_slice(b"\"\n");
    }

    unsafe fn write(&self, file: *mut c_void) {
        (env().write)(file, self.out.as_ptr() as *const c_void, self.out.len());
    }
}

/// PRVM_ED_Write
///
/// # Safety
/// `prog` is loaded, `ed` is one of its entities, `file` is an open qfile_t.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_writeedict(prog: *mut Prog, file: *mut c_void, ed: *mut Edict) {
    let mut t = Text::new();
    t.out.extend_from_slice(b"{\n");
    let verbose = (*env().developer_entityparsing).integer != 0;
    let num = if (*ed).free { 0 } else { (*prog).numfielddefs };
    for i in 1..num.max(1) as usize {
        let d = &*(*prog).fielddefs.add(i);
        let name = get_string(prog, d.s_name);
        if verbose {
            sys::Con_Printf(c"PRVM_ED_Write: at entity %d field %s\n".as_ptr(), ed.offset_from((*prog).edicts) as c_int, name);
        }
        // skips the _x, _y, _z of vectors, and any other _? (some mods expect those not to be saved)
        if let [.., b'_', _] = text(name) {
            continue;
        }
        let val = (*ed).fields.ip.add(d.ofs as usize);
        let type_ = d.type_ & !DEF_SAVEGLOBAL;
        if (0..type_size(type_)).all(|j| *val.add(j) == 0) {
            continue;
        }
        t.pair(prog, name, type_, val, |line, size| {
            // the number is the field's, as in the C
            (env().snprintf)(line, size, c"PRVM_ED_Write, ent=%d, name=%s".as_ptr(), i as c_int, name);
        });
    }
    t.out.extend_from_slice(b"}\n");
    t.write(file);
}

/// PRVM_ED_WriteGlobals
///
/// # Safety
/// `prog` is loaded, `file` is an open qfile_t.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_writeglobals(prog: *mut Prog, file: *mut c_void) {
    let mut t = Text::new();
    t.out.extend_from_slice(b"{\n");
    let verbose = (*env().developer_entityparsing).integer != 0;
    for i in 0..(*prog).numglobaldefs.max(0) as usize {
        let d = &*(*prog).globaldefs.add(i);
        let type_ = d.type_ & !DEF_SAVEGLOBAL;
        if d.type_ & DEF_SAVEGLOBAL == 0 || !matches!(type_, EV_STRING | EV_FLOAT | EV_ENTITY) {
            continue;
        }
        let name = get_string(prog, d.s_name);
        if verbose {
            sys::Con_Printf(c"PRVM_ED_WriteGlobals: at global %s\n".as_ptr(), name);
        }
        t.pair(prog, name, type_, (*prog).globals.ip.add(d.ofs as usize), |line, size| {
            (env().snprintf)(line, size, c"PRVM_ED_WriteGlobals, name=%s".as_ptr(), name);
        });
    }
    t.out.extend_from_slice(b"}\n");
    t.write(file);
}
