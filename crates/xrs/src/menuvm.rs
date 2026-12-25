// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/mvm_cmds.c of DarkPlaces; the original copyright and licence above
// carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Builtins of the menu's QuakeC program: the server list and its filters, video modes, game directories.
//!
//! They have the C's signature, so the table of builtins points straight at them. prog->error_cmd leaves by longjmp:
//! nothing here holds anything to drop.
//!
//! What stays in C (mvm_cmds.c): builtins that only hand their parameters to one engine function or set or get one
//! variable (mouse and keyboard target, Write*, crypto_*, cin_*, registercommand), the table of builtins, and
//! GameCommand's setjmp.

use crate::netchan::slist::{Entry, Info, Mask, MASKS, TOTAL};
use crate::netchan::text::{cstr, strlcpy};
use crate::qcvm::*;
use core::ffi::{c_char, c_int, c_uint, CStr};

/// serverlist_infofield_t
mod field {
    pub const CNAME: i32 = 0;
    pub const PING: i32 = 1;
    pub const GAME: i32 = 2;
    pub const MOD: i32 = 3;
    pub const MAP: i32 = 4;
    pub const NAME: i32 = 5;
    pub const MAXPLAYERS: i32 = 6;
    pub const NUMPLAYERS: i32 = 7;
    pub const PROTOCOL: i32 = 8;
    pub const NUMBOTS: i32 = 9;
    pub const NUMHUMANS: i32 = 10;
    pub const FREESLOTS: i32 = 11;
    pub const QCSTATUS: i32 = 12;
    pub const PLAYERS: i32 = 13;
    pub const CATEGORY: i32 = 14;
    pub const ISFAVORITE: i32 = 15;
    /// the names, in this order
    pub const NAMES: [&str; 16] =
        ["cname", "ping", "game", "mod", "map", "name", "maxplayers", "numplayers", "protocol", "numbots", "numhumans", "freeslots", "qcstatus", "players", "category", "isfavorite"];
}

/// video_resolution_t of menu.h
#[repr(C)]
pub struct Resolution {
    kind: *const c_char,
    width: c_int,
    height: c_int,
    conwidth: c_int,
    conheight: c_int,
    pixelheight: f64,
}

/// xrs_mvm_env_t of mvm_cmds.c
#[repr(C)]
pub struct Env {
    pub cache: *const *mut Entry,
    pub viewlist: *const [u16; TOTAL],
    pub viewcount: *const c_uint,
    pub callbackentry: *const *const Entry,
    pub andmasks: *mut [Mask; MASKS],
    pub ormasks: *mut [Mask; MASKS],
    /// for getserverliststat: viewcount, cachecount, masterquerycount, masterreplycount, serverquerycount,
    /// serverreplycount, sortbyfield, sortflags (an enum is unsigned too)
    pub stats: [*const c_uint; 8],
    /// the video modes found and those always there
    pub resolutions: *const *const Resolution,
    pub resolutions_count: *const c_int,
    pub hardcoded: *const Resolution,
    pub hardcoded_count: *const c_int,
    /// VID_GetDesktopMode: width, height, and the height of a pixel
    pub desktop_mode: unsafe extern "C" fn(*mut f32),
    /// the name and description of a game directory, false if it doesn't exist
    pub gamedir: unsafe extern "C" fn(c_int, *mut *const c_char, *mut *const c_char) -> bool,
    pub get_string: unsafe extern "C" fn(*mut Prog, c_int) -> *const c_char,
    pub set_tempstring: unsafe extern "C" fn(*mut Prog, *const c_char, usize) -> c_int,
    pub warning: unsafe extern "C" fn(*mut Prog, *const c_char, ...),
    /// VM_CheckEmptyString
    pub check_empty: unsafe extern "C" fn(*mut Prog, *const c_char),
}

extern "C" {
    static xrs_mvm_env: Env;
}

#[inline(always)]
fn env() -> &'static Env {
    // SAFETY: the engine's constant table
    unsafe { &*core::ptr::addr_of!(xrs_mvm_env) }
}

/// PRVM_G_STRING
unsafe fn string(vm: Vm, ofs: usize) -> *const c_char {
    (env().get_string)(vm.0, vm.int(ofs))
}

/// VM_M_getresolution: vector(float number[, float fullscreen]); -1 is the desktop's
///
/// # Safety
/// As all of these: a builtin of the menu's program, called by it.
#[no_mangle]
pub unsafe extern "C" fn xrs_mvm_getresolution(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_M_getresolution", 1, 2);
    let nr = vm.float_int(PARM0);
    let (list, count) = if vm.argc() <= 1 || vm.float_int(PARM1) != 0 {
        (*env().resolutions, *env().resolutions_count)
    } else {
        (env().hardcoded, *env().hardcoded_count)
    };
    let mut size = [0.0; 3];
    if nr == -1 {
        (env().desktop_mode)(size.as_mut_ptr());
    } else if nr >= 0 && nr < count {
        let r = &*list.add(nr as usize);
        size = [r.width as f32, r.height as f32, r.pixelheight as f32];
    }
    vm.return_vector(size);
}

/// VM_M_getgamedirinfo: string(float number, float item); item 0 is the name, 1 the description
///
/// # Safety
/// As xrs_mvm_getresolution.
#[no_mangle]
pub unsafe extern "C" fn xrs_mvm_getgamedirinfo(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_getgamedirinfo", 2);
    let (nr, item) = (vm.float_int(PARM0), vm.float_int(PARM1));
    vm.return_int(0);
    let mut texts = [core::ptr::null(); 2];
    let [name, description] = &mut texts;
    if (item == 0 || item == 1) && (env().gamedir)(nr, name, description) {
        let text = texts[item as usize];
        vm.return_int((env().set_tempstring)(prog, text, CStr::from_ptr(text).count_bytes()));
    }
}

/// VM_M_getserverliststat: float(float type)
///
/// # Safety
/// As xrs_mvm_getresolution.
#[no_mangle]
pub unsafe extern "C" fn xrs_mvm_getserverliststat(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_M_getserverliststat", 1);
    vm.return_float(0.0);
    let kind = vm.float_int(PARM0);
    match env().stats.get(kind as usize) {
        Some(&n) => vm.return_float(*n as f32),
        None => warning!(vm, c"VM_M_getserverliststat: bad type (%i) passed!\n", kind),
    }
}

/// a filter by its number in the program: 0 and up must all match, one of those from 512 on
unsafe fn mask(nr: c_int) -> Option<&'static mut Mask> {
    let index = |first: c_int| nr.checked_sub(first).and_then(|i| usize::try_from(i).ok()).filter(|&i| i < MASKS);
    if let Some(i) = index(0) {
        return Some(&mut (*env().andmasks)[i]);
    }
    index(512).map(|i| &mut (*env().ormasks)[i])
}

/// VM_M_setserverlistmaskstring: void(float mask, float field, string text, float op)
///
/// # Safety
/// As xrs_mvm_getresolution.
#[no_mangle]
pub unsafe extern "C" fn xrs_mvm_setserverlistmaskstring(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_M_setserverlistmaskstring", 4);
    let text = string(vm, PARM2);
    let nr = vm.float_int(PARM0);
    let Some(mask) = mask(nr) else {
        return warning!(vm, c"VM_M_setserverlistmaskstring: invalid mask number (%i) passed!\n", nr);
    };
    let fld = vm.float_int(PARM1);
    let info = &mut mask.info;
    let (to, len): (&mut [u8], _) = match fld {
        field::CNAME => (&mut info.cname, &mut info.cname_len),
        field::NAME => (&mut info.name, &mut info.name_len),
        field::QCSTATUS => (&mut info.qcstatus, &mut info.qcstatus_len),
        field::PLAYERS => (&mut info.players, &mut info.players_len),
        field::MAP => (&mut info.map, &mut info.map_len),
        field::MOD => (&mut info.mod_, &mut info.mod_len),
        field::GAME => (&mut info.game, &mut info.game_len),
        _ => return warning!(vm, c"VM_M_setserverlistmaskstring: Bad field number (%i) passed!\n", fld),
    };
    *len = strlcpy(to, cstr(text), c"VM_M_setserverlistmaskstring");
    mask.active = true;
    mask.tests[fld as usize] = vm.float_int(PARM3);
}

/// VM_M_setserverlistmasknumber: void(float mask, float field, float number, float op)
///
/// # Safety
/// As xrs_mvm_getresolution.
#[no_mangle]
pub unsafe extern "C" fn xrs_mvm_setserverlistmasknumber(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_M_setserverlistmasknumber", 4);
    let nr = vm.float_int(PARM0);
    let Some(mask) = mask(nr) else {
        return warning!(vm, c"VM_M_setserverlistmasknumber: invalid mask number (%i) passed!\n", nr);
    };
    let (number, fld) = (vm.float_int(PARM2), vm.float_int(PARM1));
    let info = &mut mask.info;
    match fld {
        field::MAXPLAYERS => info.maxplayers = number,
        field::NUMPLAYERS => info.numplayers = number,
        field::NUMBOTS => info.numbots = number,
        field::NUMHUMANS => info.numhumans = number,
        field::PING => info.ping = number,
        field::PROTOCOL => info.protocol = number,
        field::FREESLOTS => info.freeslots = number,
        field::CATEGORY => info.category = number,
        field::ISFAVORITE => info.isfavorite = number != 0,
        _ => return warning!(vm, c"VM_M_setserverlistmasknumber: Bad field number (%i) passed!\n", fld),
    }
    mask.active = true;
    mask.tests[fld as usize] = vm.float_int(PARM3);
}

/// the server that the program asks about: one in the view, or with -1 the one it is called back for
unsafe fn server(vm: Vm) -> Option<*const Entry> {
    let nr = vm.float_int(PARM1);
    let callback = *env().callbackentry;
    if nr == -1 && !callback.is_null() {
        return Some(callback);
    }
    if nr < 0 || nr as c_uint >= *env().viewcount {
        // (the same name for both builtins)
        warning!(vm, c"VM_M_getserverliststring: bad hostnr (%i) passed!\n", nr);
        return None;
    }
    Some((*env().cache).add((*env().viewlist)[nr as usize] as usize))
}

/// VM_M_getserverliststring: string(float field, float server)
///
/// # Safety
/// As xrs_mvm_getresolution.
#[no_mangle]
pub unsafe extern "C" fn xrs_mvm_getserverliststring(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_M_getserverliststring", 2);
    vm.return_int(0);
    let Some(entry) = server(vm) else { return };
    let info: *const Info = &raw const (*entry).info;
    let fld = vm.float_int(PARM0);
    // the lengths are as large as the text at most, whoever wrote it
    let (text, len): (*const u8, c_uint) = match fld {
        field::CNAME => ((&raw const (*info).cname).cast(), (*info).cname_len),
        field::NAME => ((&raw const (*info).name).cast(), (*info).name_len),
        field::QCSTATUS => ((&raw const (*info).qcstatus).cast(), (*info).qcstatus_len),
        field::PLAYERS => ((&raw const (*info).players).cast(), (*info).players_len),
        field::GAME => ((&raw const (*info).game).cast(), (*info).game_len),
        field::MOD => ((&raw const (*info).mod_).cast(), (*info).mod_len),
        field::MAP => ((&raw const (*info).map).cast(), (*info).map_len),
        1024 => ((&raw const (*entry).line1).cast(), (*entry).line1_len),
        1025 => ((&raw const (*entry).line2).cast(), (*entry).line2_len),
        _ => return warning!(vm, c"VM_M_getserverliststring: bad field number (%i) passed!\n", fld),
    };
    vm.return_int((env().set_tempstring)(prog, text.cast(), len as usize));
}

/// VM_M_getserverlistnumber: float(float field, float server)
///
/// # Safety
/// As xrs_mvm_getresolution.
#[no_mangle]
pub unsafe extern "C" fn xrs_mvm_getserverlistnumber(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_M_getserverlistnumber", 2);
    vm.return_int(0);
    let Some(entry) = server(vm) else { return };
    let info = &(*entry).info;
    let fld = vm.float_int(PARM0);
    vm.return_float(match fld {
        field::MAXPLAYERS => info.maxplayers as f32,
        field::NUMPLAYERS => info.numplayers as f32,
        field::NUMBOTS => info.numbots as f32,
        field::NUMHUMANS => info.numhumans as f32,
        field::FREESLOTS => info.freeslots as f32,
        // a listed server that times out while net_slist_pause keeps it
        field::PING if info.ping == 0 => f32::INFINITY,
        field::PING => info.ping as f32,
        field::PROTOCOL => info.protocol as f32,
        field::CATEGORY => info.category as f32,
        field::ISFAVORITE => info.isfavorite as u8 as f32,
        _ => return warning!(vm, c"VM_M_getserverlistnumber: bad field number (%i) passed!\n", fld),
    });
}

/// VM_M_getserverlistindexforkey: float(string key); -1 for one that doesn't exist
///
/// # Safety
/// As xrs_mvm_getresolution.
#[no_mangle]
pub unsafe extern "C" fn xrs_mvm_getserverlistindexforkey(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_M_getserverlistindexforkey", 1);
    let key = string(vm, PARM0);
    (env().check_empty)(prog, key);
    let key = cstr(key);
    vm.return_float(field::NAMES.iter().position(|name| name.as_bytes() == key).map_or(-1.0, |i| i as f32));
}
