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

//! Entities from text: those of a map, a savegame or the game itself, and the calls of their spawn functions.

use super::edict::{always_allow, note_free, xrs_prvm_alloc, xrs_prvm_free};
use super::engine::*;
use super::print::xrs_prvm_printedict;
use crate::msg::token::xrs_com_parsetoken_simple;
use crate::progs::find::{xrs_progs_findfunction, xrs_progs_findglobal};
use crate::progs::parse::{xrs_progs_parseedict, PARSE_EDICT, PARSE_EOF, PARSE_NO_DATA};
use crate::progs::strings::alloc_string;
use crate::qcvm::Vm;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::{null, null_mut};

/// calls a function of the program with the entity as `self`; `self` stays that
unsafe fn call(prog: *mut Prog, ed: *const Edict, function: c_int, error: &'static CStr) {
    *global!(prog, time) = *env().servertime as f32;
    *global!(prog, self_).cast::<c_int>() = num_for(prog, ed);
    Vm(prog).execute(function, error);
}

/// PRVM_ED_CallPrespawnFunction
///
/// # Safety
/// `ed` is an entity of the loaded program `prog`.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_prespawn(prog: *mut Prog, ed: *mut Edict) {
    let f = (*prog).funcoffsets.SV_OnEntityPreSpawnFunction;
    if f != 0 {
        call(prog, ed, f, c"QC function SV_OnEntityPreSpawnFunction is missing");
    }
}

/// PRVM_ED_CallPostspawnFunction
///
/// # Safety
/// `ed` is an entity of the loaded program `prog`.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_postspawn(prog: *mut Prog, ed: *mut Edict) {
    let f = (*prog).funcoffsets.SV_OnEntityPostSpawnFunction;
    if f != 0 && !(*ed).free {
        call(prog, ed, f, c"QC function SV_OnEntityPostSpawnFunction is missing");
    }
}

/// the text of the entity for a program that parses it itself (FTE's __fullspawndata), with tabs for its line ends
unsafe fn give_spawndata(prog: *mut Prog, start: *const c_char, end: *const c_char) {
    let def = xrs_progs_findglobal(prog, c"__fullspawndata".as_ptr());
    if def.is_null() || (*def).ofs >= (*prog).numglobals as u32 {
        return;
    }
    let len = end.offset_from(start).max(0) as usize;
    let mut copy = null_mut();
    let num = alloc_string(prog, len + 1, &mut copy);
    *(*prog).globals.ip.add((*def).ofs as usize) = num;
    for i in 0..len {
        let c = *start.add(i);
        *copy.add(i) = if c == b'\n' as c_char { b'\t' as c_char } else { c };
    }
    *copy.add(len) = 0;
}

/// PRVM_ED_CallSpawnFunction: calls the function named like the entity's class, or removes the entity. `start` to
/// `data` is its text, if it has one. Returns whether the entity stays.
///
/// # Safety
/// `ed` is an entity of the loaded program `prog`.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_spawn(prog: *mut Prog, ed: *mut Edict, data: *const c_char, start: *const c_char) -> bool {
    if (*ed).free {
        xrs_prvm_free(prog, ed);
        return false;
    }
    if *field!(prog, ed, classname).cast::<c_int>() == 0 {
        say!(c"No classname for:\n");
        xrs_prvm_printedict(prog, ed, null());
        xrs_prvm_free(prog, ed);
        return false;
    }
    if !data.is_null() && !start.is_null() {
        give_spawndata(prog, start, data);
    }
    let class = get_string(prog, *field!(prog, ed, classname).cast());
    let mut name = Buf::<1024>::new();
    print_to!(name, c"spawnfunc_%s", class);
    let mut func = xrs_progs_findfunction(prog, name.ptr());
    if func.is_null() && *global!(prog, require_spawnfunc_prefix) == 0.0 {
        func = xrs_progs_findfunction(prog, class);
    }
    if !func.is_null() {
        call(prog, ed, func.offset_from((*prog).functions) as c_int, c"");
        return true;
    }
    let f = (*prog).funcoffsets.SV_OnEntityNoSpawnFunction;
    if f != 0 {
        call(prog, ed, f, c"QC function SV_OnEntityNoSpawnFunction is missing");
        return true;
    }
    debug!(c"No spawn function for:\n");
    if (*env().developer).integer > 0 {
        xrs_prvm_printedict(prog, ed, null());
    }
    xrs_prvm_free(prog, ed);
    false
}

/// PRVM_ED_LoadFromFile: makes the entities a text describes and calls their spawn functions. The first one is the
/// world if the program waits for it.
///
/// # Safety
/// `prog` is a loaded program with its entities, `data` is terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_loadfromfile(prog: *mut Prog, mut data: *const c_char) {
    let token = progs_env().com_token;
    let (mut parsed, mut inhibited, mut spawned, mut died) = (0, 0, 0, 0);
    always_allow(realtime());
    loop {
        let start = data;
        if !xrs_com_parsetoken_simple(&mut data, false, false, true, token, progs_env().com_token_len) {
            break;
        }
        if *token != b'{' as c_char {
            error!(prog, c"PRVM_ED_LoadFromFile: %s: found %s when expecting {", (*prog).name, token);
        }
        let ed = if (*prog).loadintoworld {
            (*prog).loadintoworld = false;
            edict_num(prog, 0)
        } else {
            // its fields are empty, unless the program's init_edict set some
            let ed = xrs_prvm_alloc(prog);
            core::ptr::write_bytes((*ed).fields.fp, 0, (*prog).entityfields as usize);
            ed
        };
        let mut bad = 0;
        match xrs_progs_parseedict(prog, &mut data, ed, false, &mut bad) {
            0 => {}
            PARSE_EOF => error!(prog, c"PRVM_ED_ParseEdict: EOF without closing brace"),
            PARSE_NO_DATA => error!(prog, c"PRVM_ED_ParseEdict: closing brace without data"),
            PARSE_EDICT => error!(prog, c"PRVM_EDICT_NUM: %s: bad number %i (called at %s:%i)", (*prog).name, bad, c"prvm.rs".as_ptr(), line!()),
            _ => error!(prog, c"PRVM_ED_ParseEdict: parse error"),
        }
        if (*ed).free {
            note_free(prog, ed);
        }
        parsed += 1;

        if !callback!(prog, load_edict, ed) {
            xrs_prvm_free(prog, ed);
            inhibited += 1;
            continue;
        }
        xrs_prvm_prespawn(prog, ed);
        if (*ed).free {
            inhibited += 1;
            continue;
        }
        (env().link_edict)(ed);
        if !xrs_prvm_spawn(prog, ed, data, start) {
            continue;
        }
        xrs_prvm_postspawn(prog, ed);
        spawned += 1;
        if (*ed).free {
            died += 1;
        }
    }
    debug!(c"%s: %i new entities parsed, %i new inhibited, %i (%i new) spawned (whereas %i removed self, %i stayed)\n", (*prog).name, parsed as c_int, inhibited as c_int, (*prog).num_edicts, spawned as c_int, died as c_int, (spawned - died) as c_int);
    always_allow(0.0);
}
