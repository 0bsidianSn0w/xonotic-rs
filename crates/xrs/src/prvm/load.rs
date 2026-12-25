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

//! What follows the file when a program is loaded: line numbers, the globals that follow cvars, and where the
//! program has the fields, globals and functions the engine knows.

use super::engine::*;
use crate::cltrace::c_int as float_to_int;
use crate::progs::find::{xrs_progs_findfield, xrs_progs_findfunction, xrs_progs_findglobal};
use crate::progs::strings::set_engine_string;
use crate::progs::types::{alloc, free, is_white, strlcpy};
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::null;

const CF_PRIVATE: u32 = crate::cmdcvar::types::CF_PRIVATE;

/// PRVM_LoadLNO: the source lines of the statements, from a file beside the program
///
/// # Safety
/// `prog` has its file, `filename` is terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_loadlno(prog: *mut Prog, filename: *const c_char) {
    let mut name = Buf::<512>::new();
    (env().stripextension)(filename, name.ptr(), name.size());
    let len = strlen(name.ptr());
    strlcpy(c"PRVM_LoadLNO", line!(), name.ptr().add(len), c".lno".as_ptr(), name.size() - len);
    let mut size = 0i64;
    let file = (env().loadfile)(name.ptr(), *env().tempmempool, false, &mut size);
    if file.is_null() {
        return;
    }
    let data = core::slice::from_raw_parts(file, size.max(0) as usize);
    if let Some((lines, columns)) = line_numbers(prog, data) {
        (*prog).statement_linenums = copy(prog, lines);
        if let Some(columns) = columns {
            (*prog).statement_columnnums = copy(prog, columns);
        }
    }
    free(file);
}

unsafe fn copy(prog: *mut Prog, from: &[u8]) -> *mut c_int {
    let to = alloc(prog, from.len());
    core::ptr::copy_nonoverlapping(from.as_ptr(), to, from.len());
    to as *mut c_int
}

/// the lines, and the columns if there are some (gmqcc), of a file that belongs to this program
unsafe fn line_numbers(prog: *const Prog, data: &[u8]) -> Option<(&[u8], Option<&[u8]>)> {
    let bytes = (*prog).progs_numstatements.max(0) as usize * 4;
    let (header, rest) = data.split_at_checked(24)?;
    let lines = rest.get(..bytes)?;
    let word = |i: usize| i32::from_le_bytes([header[i * 4], header[i * 4 + 1], header[i * 4 + 2], header[i * 4 + 3]]);
    let same = &header[..4] == b"LNOF" && word(1) == 1 && word(2) == (*prog).progs_numglobaldefs && word(3) == (*prog).progs_numglobals && word(4) == (*prog).progs_numfielddefs && word(5) == (*prog).progs_numstatements;
    // the C wants something behind the columns
    let columns = if rest.len() > bytes * 2 { rest.get(bytes..bytes * 2) } else { None };
    same.then_some((lines, columns))
}

/// PRVM_FindOffsets: the offsets of all fields, globals and functions the engine knows; -1 or function 0 for those the
/// program has not. The tables are the names in prvm_offsets.h, which also declares the offsets, all ints.
///
/// # Safety
/// `prog` has its file; the tables have as many names as the program has offsets of that kind.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_findoffsets(prog: *mut Prog, fields: *const *const c_char, numfields: c_int, globals: *const *const c_char, numglobals: c_int, functions: *const *const c_char, numfunctions: c_int) {
    // a void def may be behind the last field or global
    let ofs = |def: *const Def, limit: c_int| if def.is_null() || (*def).ofs >= limit as u32 { -1 } else { (*def).ofs as c_int };
    let out = (&raw mut (*prog).fieldoffsets).cast::<c_int>();
    for i in 0..numfields as usize {
        *out.add(i) = ofs(xrs_progs_findfield(prog, *fields.add(i)), (*prog).entityfields);
    }
    let out = (&raw mut (*prog).globaloffsets).cast::<c_int>();
    for i in 0..numglobals as usize {
        *out.add(i) = ofs(xrs_progs_findglobal(prog, *globals.add(i)), (*prog).numglobals);
    }
    let out = (&raw mut (*prog).funcoffsets).cast::<c_int>();
    for i in 0..numfunctions as usize {
        let f = xrs_progs_findfunction(prog, *functions.add(i));
        *out.add(i) = if f.is_null() { 0 } else { f.offset_from((*prog).functions) as c_int };
    }
}

const LOAD: &CStr = c"PRVM_Prog_Load";

/// The globals named autocvar_ and a cvar get that cvar's value, now and whenever it changes (Cvar_Set). If there is
/// no such cvar, it is made, with the global's value.
///
/// # Safety
/// `prog` has its file and its console_cmd.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_autocvars(prog: *mut Prog) {
    let which = index_of(prog);
    let cmd = (*prog).console_cmd as *const CmdState;
    let mut var = (*(*cmd).cvars).vars;
    while !var.is_null() {
        (*var).globaldefindex[which] = -1;
        var = (*var).next;
    }
    let num = (*prog).numglobaldefs;
    let mut i = 0;
    while i < num {
        let def = &*(*prog).globaldefs.add(i as usize);
        let name = get_string(prog, def.s_name);
        if text(name).starts_with(b"autocvar_") && !is_component(text(name)) {
            let var = (env().findvar)((*cmd).cvars as *mut c_void, name.add(9), (*cmd).cvars_flagsmask);
            if var.is_null() {
                i = create(prog, cmd, i, name);
            } else if (*var).flags & CF_PRIVATE != 0 {
                say!(c"%s: private cvar for autocvar global %s in %s\n", LOAD.as_ptr(), name, (*prog).name);
            } else if follow(prog, var, def, name) {
                (*var).globaldefindex[which] = i;
            }
        }
        i += 1;
    }
}

unsafe fn invalid_type(prog: *mut Prog, name: *const c_char) {
    say!(c"%s: invalid type of autocvar global %s in %s\n", LOAD.as_ptr(), name, (*prog).name);
}

/// gives a string global the cvar's string, which Cvar_Set replaces when it changes
unsafe fn follow_string(prog: *mut Prog, var: *mut Cvar, val: *mut c_int) {
    let num = set_engine_string(prog, (*var).string);
    if num < 0 {
        error!(prog, c"PRVM_SetEngineString: s in prog->strings area");
    }
    *val = num;
    (*var).globaldefindex_stringno[index_of(prog)] = num;
}

/// the value of a cvar to its global, as Cvar_Set does it
unsafe fn follow(prog: *mut Prog, var: *mut Cvar, def: &Def, name: *const c_char) -> bool {
    let val = (*prog).globals.fp.add(def.ofs as usize);
    match def.type_ & !DEF_SAVEGLOBAL {
        EV_FLOAT => *val = (*var).value,
        EV_VECTOR => {
            let mut s = (*var).string;
            let mut v = [0.0; 3];
            for v in &mut v {
                while *s != 0 && is_white(*s as u8) {
                    s = s.add(1);
                }
                if *s == 0 {
                    break;
                }
                *v = atof(s) as f32;
                while !is_white(*s as u8) {
                    s = s.add(1);
                }
            }
            val.cast::<[f32; 3]>().write_unaligned(v);
        }
        EV_STRING => follow_string(prog, var, val.cast()),
        _ => {
            invalid_type(prog, name);
            return false;
        }
    }
    true
}

/// writes a float with the fewest of 7 to 9 digits that keep it; returns how many
unsafe fn shortest(buf: &mut Buf<128>, f: f32) -> c_int {
    for digits in 7..=9 {
        print_to!(buf, c"%.*g", digits as c_int, f as f64);
        if atof(buf.ptr()) as f32 == f {
            return digits;
        }
    }
    9
}

/// Makes the cvar of the def `i`. Returns where the search for the next one goes on.
unsafe fn create(prog: *mut Prog, cmd: *const CmdState, i: c_int, name: *const c_char) -> c_int {
    let def = &*(*prog).globaldefs.add(i as usize);
    let val = (*prog).globals.fp.add(def.ofs as usize);
    let mut buf = Buf::<128>::new();
    let mut value = buf.ptr() as *const c_char;
    // The C uses the same variable for the components of a vector and for the defs. So after making a cvar for a
    // vector it takes def 3 for the vector's, and goes on behind that one: the defs in between are done twice, which
    // changes nothing as they have cvars by then.
    let mut at = i;
    debug!(c"%s: no cvar for autocvar global %s in %s, creating...\n", LOAD.as_ptr(), name, (*prog).name);
    match def.type_ & !DEF_SAVEGLOBAL {
        EV_FLOAT => {
            let n = float_to_int(*val);
            if n as f32 == *val {
                print_to!(buf, c"%i", n);
            } else {
                shortest(&mut buf, *val);
            }
        }
        EV_VECTOR => {
            let v = [*val, *val.add(1), *val.add(2)];
            let digits = v.map(|f| shortest(&mut buf, f));
            print_to!(buf, c"%.*g %.*g %.*g", digits[0], v[0] as f64, digits[1], v[1] as f64, digits[2], v[2] as f64);
            // unless there is no def 3, where the C reads behind the table
            if (*prog).numglobaldefs > 3 {
                at = 3;
            }
        }
        EV_STRING => value = get_string(prog, *val.cast()),
        _ => {
            invalid_type(prog, name);
            return i;
        }
    }
    let var = (env().getvar)((*cmd).cvars as *mut c_void, name.add(9), value, (*cmd).cvars_flagsmask, null());
    if var.is_null() {
        error!(prog, c"%s: could not create cvar for autocvar global %s in %s", LOAD.as_ptr(), name, (*prog).name);
    }
    if (*(*prog).globaldefs.add(at as usize)).type_ & !DEF_SAVEGLOBAL == EV_STRING {
        follow_string(prog, var, val.cast());
    }
    (*var).globaldefindex[index_of(prog)] = at;
    at
}
