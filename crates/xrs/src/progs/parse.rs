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

//! Entity and savegame text to values.
//!
//! What a key becomes is the C's, with its quirks: "angle" and "light" are renamed, trailing spaces of keys go, and
//! once a key of sv_entfields_noescapes was seen, the rest of that entity is parsed without escapes.

use super::find::{xrs_progs_findfield, xrs_progs_findfunction, xrs_progs_findglobal};
use super::strings::{alloc_string, get_string};
use super::types::*;
use crate::msg::token::{xrs_com_parsetoken_console, xrs_com_parsetoken_simple};
use crate::sys;
use core::ffi::{c_char, c_int};
use core::ptr::null_mut;

/// what the callers raise, see PRVM_RaiseParseError in prvm_edict.c
pub const PARSE_EOF: c_int = 1;
pub const PARSE_NO_DATA: c_int = 2;
pub const PARSE_ERROR: c_int = 3;
/// an entity number that can't be; it is in `bad`
pub const PARSE_EDICT: c_int = 4;

unsafe fn token(data: *mut *const c_char, parsebackslash: bool) -> bool {
    xrs_com_parsetoken_simple(data, false, parsebackslash, true, env().com_token, env().com_token_len)
}

unsafe fn skip_white(mut s: *const c_char) -> *const c_char {
    while *s != 0 && is_white(*s as u8) {
        s = s.add(1);
    }
    s
}

/// PRVM_ED_ParseEpair: 1 done, 0 not (after a message), -1 with an invalid entity number in `bad`
///
/// # Safety
/// `ent` is NULL (then `key` is a global) or an entity of the loaded `prog`; `key` is one of its defs, `s` is
/// terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_parseepair(prog: *mut Prog, ent: *mut Edict, key: *const Def, s: *const c_char, parsebackslash: bool, bad: *mut c_int) -> c_int {
    let key = &*key;
    let ofs = key.ofs as usize;
    let val = |prog: *mut Prog| if ent.is_null() { (*prog).globals.ip.add(ofs) } else { (*ent).fields.ip.add(ofs) };
    match key.type_ & !DEF_SAVEGLOBAL {
        EV_STRING => {
            let from = text(s);
            let mut new = null_mut();
            *val(prog) = alloc_string(prog, from.len() + 1, &mut new);
            // the memory is zeroed: the terminator is there
            let mut to = new as *mut u8;
            if !parsebackslash || !from.contains(&b'\\') {
                core::ptr::copy_nonoverlapping(from.as_ptr(), to, from.len());
                return 1;
            }
            let mut i = 0;
            while i < from.len() {
                let mut c = from[i];
                if c == b'\\' && i + 1 < from.len() {
                    i += 1;
                    c = match from[i] {
                        b'n' => b'\n',
                        b'r' => b'\r',
                        c => c,
                    };
                }
                *to = c;
                to = to.add(1);
                i += 1;
            }
        }
        EV_FLOAT => *(val(prog) as *mut f32) = atof(skip_white(s)) as f32,
        EV_VECTOR => {
            let v = val(prog) as *mut f32;
            let mut s = s;
            for i in 0..3 {
                s = skip_white(s);
                if *s == 0 {
                    break;
                }
                *v.add(i) = atof(s) as f32;
                while !is_white(*s as u8) {
                    s = s.add(1);
                }
                if *s == 0 {
                    break;
                }
            }
        }
        EV_ENTITY => {
            let i = atoi(skip_white(s));
            if i >= (*prog).limit_edicts {
                sys::Con_Printf(c"PRVM_ED_ParseEpair: ev_entity reference too large (edict %u >= MAX_EDICTS %u) on %s\n".as_ptr(), i, (*prog).limit_edicts, (*prog).name);
            }
            while i >= (*prog).max_edicts {
                let before = (*prog).max_edicts;
                (env().increase_edicts)(prog);
                if (*prog).max_edicts == before {
                    break; // the C tries for ever
                }
            }
            if i < 0 || i >= (*prog).max_edicts {
                *bad = i;
                return -1;
            }
            // increase_edicts moves the fields, so not before here
            *val(prog) = i;
        }
        EV_FIELD => {
            if *s as u8 != b'.' {
                sys::Con_DPrintf(c"PRVM_ED_ParseEpair: Bogus field name %s in %s\n".as_ptr(), s, (*prog).name);
                return 0;
            }
            let def = xrs_progs_findfield(prog, s.add(1));
            if def.is_null() {
                sys::Con_DPrintf(c"PRVM_ED_ParseEpair: Can't find field %s in %s\n".as_ptr(), s, (*prog).name);
                return 0;
            }
            *val(prog) = (*def).ofs as i32;
        }
        EV_FUNCTION => {
            let func = xrs_progs_findfunction(prog, s);
            if func.is_null() {
                sys::Con_Printf(c"PRVM_ED_ParseEpair: Can't find function %s in %s\n".as_ptr(), s, (*prog).name);
                return 0;
            }
            *val(prog) = func.offset_from((*prog).functions) as i32;
        }
        _ => {
            sys::Con_Printf(c"PRVM_ED_ParseEpair: Unknown key->type %i for key \"%s\" on %s\n".as_ptr(), key.type_, get_string(prog, key.s_name), (*prog).name);
            return 0;
        }
    }
    1
}

/// PRVM_ED_ParseGlobals: 0 or a PARSE_* error
///
/// # Safety
/// `prog` is loaded, `data` is terminated or NULL.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_parseglobals(prog: *mut Prog, mut data: *const c_char, bad: *mut c_int) -> c_int {
    let com_token = env().com_token;
    let verbose = (*env().developer_entityparsing).integer != 0;
    let mut keyname = [0 as c_char; LINE];
    loop {
        if !token(&mut data, false) {
            return PARSE_EOF;
        }
        if *com_token as u8 == b'}' {
            return 0;
        }
        if verbose {
            sys::Con_Printf(c"Key: \"%s\"".as_ptr(), com_token);
        }
        strlcpy(c"PRVM_ED_ParseGlobals", line!(), keyname.as_mut_ptr(), com_token, LINE);
        if !token(&mut data, true) {
            return PARSE_EOF;
        }
        if verbose {
            sys::Con_Printf(c" \"%s\"\n".as_ptr(), com_token);
        }
        if *com_token as u8 == b'}' {
            return PARSE_NO_DATA;
        }
        let key = xrs_progs_findglobal(prog, keyname.as_ptr());
        if key.is_null() {
            sys::Con_DPrintf(c"'%s' is not a global on %s\n".as_ptr(), keyname.as_ptr(), (*prog).name);
            continue;
        }
        match xrs_progs_parseepair(prog, null_mut(), key, com_token, true, bad) {
            1 => {}
            0 => return PARSE_ERROR,
            _ => return PARSE_EDICT,
        }
    }
}

/// PRVM_ED_ParseEdict: 0 with `data` behind the closing brace, or a PARSE_* error
///
/// # Safety
/// `prog` is loaded, `ent` is one of its entities, `*data` is terminated or NULL.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_parseedict(prog: *mut Prog, data: *mut *const c_char, ent: *mut Edict, saveload: bool, bad: *mut c_int) -> c_int {
    let com_token = env().com_token;
    let verbose = (*env().developer_entityparsing).integer != 0;
    let mut init = false;
    let mut parsebackslash = true;
    let mut keyname = [0 as c_char; 256];
    loop {
        if !token(data, false) {
            return PARSE_EOF;
        }
        if verbose {
            sys::Con_Printf(c"Key: \"%s\"".as_ptr(), com_token);
        }
        if *com_token as u8 == b'}' {
            break;
        }

        // QuakeEd writes a yaw as "angle"
        let anglehack = strcmp(com_token, c"angle".as_ptr()) == 0;
        let name = if anglehack {
            c"angles".as_ptr()
        } else if strcmp(com_token, c"light".as_ptr()) == 0 {
            c"light_lev".as_ptr()
        } else {
            com_token
        };
        let mut n = strlcpy(c"PRVM_ED_ParseEdict", line!(), keyname.as_mut_ptr(), name, keyname.len());
        while n > 0 && keyname[n - 1] as u8 == b' ' {
            n -= 1;
            keyname[n] = 0;
        }

        // Is this key's value without escapes? Not asked again once one was: it holds for the rest of the entity.
        if !saveload && parsebackslash {
            let mut list = (*env().noescapes).string;
            while xrs_com_parsetoken_console(&mut list, com_token, env().com_token_len) {
                if strcmp(com_token, keyname.as_ptr()) == 0 {
                    parsebackslash = false;
                    break;
                }
            }
        }

        if !token(data, parsebackslash) {
            return PARSE_EOF;
        }
        if verbose {
            sys::Con_Printf(c" \"%s\"\n".as_ptr(), com_token);
        }
        if *com_token as u8 == b'}' {
            return PARSE_NO_DATA;
        }
        init = true;

        // no name (nehahra neh1m8.bsp), or a comment of the map editor
        if matches!(keyname[0] as u8, 0 | b'_') {
            continue;
        }
        let key = xrs_progs_findfield(prog, keyname.as_ptr());
        if key.is_null() {
            sys::Con_DPrintf(c"%s: '%s' is not a field\n".as_ptr(), (*prog).name, keyname.as_ptr());
            continue;
        }
        if anglehack {
            let mut temp = [0 as c_char; 32];
            strlcpy(c"PRVM_ED_ParseEdict", line!(), temp.as_mut_ptr(), com_token, temp.len());
            (env().snprintf)(com_token, LINE, c"0 %s 0".as_ptr(), temp.as_ptr());
        }
        match xrs_progs_parseepair(prog, ent, key, com_token, false, bad) {
            1 => {}
            0 => return PARSE_ERROR,
            _ => return PARSE_EDICT,
        }
    }
    if !init {
        (*ent).free = true;
        (*ent).freetime = *env().realtime;
    }
    0
}
