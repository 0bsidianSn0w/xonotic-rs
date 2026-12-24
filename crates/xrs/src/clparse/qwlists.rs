// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_parse.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! QuakeWorld's sign-on: the lists of models and sounds, then a look for each file (and for the players' skins), asking
//! the server for the missing ones one at a time.

use super::download::tell_f;
use super::engine::*;
use super::env::*;
use core::ffi::{c_char, c_int, CStr};
use core::mem::MaybeUninit;

// qw_downloadtype_t
const NONE: u32 = 0;
const SINGLE: u32 = 1;
const SKIN: u32 = 2;
const MODEL: u32 = 3;
const SOUND: u32 = 4;

/// Names up to an empty one, into the entries of `list` from `first` on. A list has at most 255 names in front of it,
/// so the index can't be out of range before it reaches the end.
///
/// # Safety
/// `e` is the C's table (see `Env`); `list` has `max` entries.
pub unsafe fn read_names(e: &Env, list: *mut [c_char; MAX_QPATH], first: c_int, max: c_int, too_many: &CStr) -> c_int {
    let mut n = first;
    loop {
        let name = e.string();
        if name.is_empty() {
            return n;
        }
        if n >= max {
            Host_Error(too_many.as_ptr());
        }
        if name.len() >= MAX_QPATH {
            Host_Error(c"Server sent a precache name of %i characters (max %i)".as_ptr(), name.len() as c_int, MAX_QPATH as c_int - 1);
        }
        strlcpy(list.add(n as usize) as *mut c_char, MAX_QPATH, name, c"CL_ParseServerInfo");
        n += 1;
    }
}

pub const TOO_MANY_MODELS: &CStr = c"Server sent too many model precaches";
pub const TOO_MANY_SOUNDS: &CStr = c"Server sent too many sound precaches";

/// QW_CL_ParseModelList
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn models(e: &Env) {
    let first = e.byte() + 1;
    read_names(e, &raw mut (*e.cl).model_name as *mut _, first, MAX_MODELS, TOO_MANY_MODELS);
    let more = e.byte();
    if more != 0 {
        return tell_f!(e, c"modellist %i %i", (*e.cl).qw_servercount, more);
    }
    begin(e, MODEL);
}

/// QW_CL_ParseSoundList
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn sounds(e: &Env) {
    let first = e.byte() + 1;
    read_names(e, &raw mut (*e.cl).sound_name as *mut _, first, MAX_SOUNDS, TOO_MANY_SOUNDS);
    let more = e.byte();
    if more != 0 {
        return tell_f!(e, c"soundlist %i %i", (*e.cl).qw_servercount, more);
    }
    begin(e, SOUND);
}

/// a complete list: look for its files
unsafe fn begin(e: &Env, kind: u32) {
    xrs_clcb_signon_stage(2);
    (*e.download).number = 0;
    (*e.download).kind = kind;
    request_next(e);
}

/// QW_CL_CheckOrDownloadFile: false if it was requested from the server
unsafe fn check_or_download(e: &Env, filename: *const c_char) -> bool {
    let file = FS_OpenVirtualFile(filename, true);
    if !file.is_null() {
        FS_Close(file);
        return true;
    }
    // download messages in a demo would be bad
    if *e.demorecording {
        Con_Printf(c"Unable to download \"%s\" when recording.\n".as_ptr(), filename);
        return true;
    }
    if (*e.netcon).is_null() {
        return true;
    }
    let d = e.download;
    strlcpy(&raw mut (*d).name as *mut c_char, MAX_QPATH, CStr::from_ptr(filename).to_bytes(), c"QW_CL_CheckOrDownloadFile");
    Con_Printf(c"Downloading %s\n".as_ptr(), filename);
    if (*d).memory.is_null() {
        (*d).maxsize = 1024 * 1024; // to start with
    }
    tell_f!(e, c"download %s", filename);
    (*d).number += 1;
    (*d).percent = 0;
    (*d).cursize = 0;
    false
}

/// the path of a sound or skin
unsafe fn check_or_download_in(e: &Env, format: &CStr, name: *const c_char) -> bool {
    let mut path = MaybeUninit::<[c_char; 1024]>::uninit();
    let path = path.as_mut_ptr() as *mut c_char;
    dpsnprintf(path, 1024, format.as_ptr(), name);
    check_or_download(e, path)
}

/// QW_CL_RequestNextDownload: goes on with the search for missing files; when nothing is missing any more, with what
/// comes after it
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn request_next(e: &Env) {
    let (d, cl) = (e.download, e.cl);
    // the file that just finished
    (*d).name[0] = 0;
    // not in a demo
    if (*e.netcon).is_null() {
        return;
    }
    match (*d).kind {
        SINGLE => {}
        SKIN => {
            if (*d).number == 0 {
                Con_Printf(c"Checking skins...\n".as_ptr());
            }
            while (*d).number < (*cl).maxclients {
                let score = e.score((*d).number);
                if (*score).name[0] != 0 && !check_or_download_in(e, c"skins/%s.pcx", &raw const (*score).qw_skin as *const c_char) {
                    return;
                }
                (*d).number += 1;
            }
            (*d).kind = NONE;
            // load any newly downloaded skins
            for i in 0..(*cl).maxclients {
                process_userinfo(e, i);
            }
            // if we're still in signon stages, request the next one
            if *e.signon != SIGNONS {
                // SIGNONS comes with the first entity update
                xrs_clcb_signon_stage(SIGNONS - 1);
                tell_f!(e, c"begin %i", (*cl).qw_servercount);
            }
        }
        MODEL => {
            if (*d).number == 0 {
                Con_Printf(c"Checking models...\n".as_ptr());
                (*d).number = 1;
            }
            while (*d).number < MAX_MODELS {
                let number = (*d).number;
                let name = &raw const (*cl).model_name[number as usize];
                match text_of(name) {
                    b"" => break,
                    b"progs/spike.mdl" => (*cl).qw_modelindex_spike = number,
                    b"progs/player.mdl" => (*cl).qw_modelindex_player = number,
                    b"progs/flag.mdl" => (*cl).qw_modelindex_flag = number,
                    b"progs/s_explod.spr" => (*cl).qw_modelindex_s_explod = number,
                    _ => {}
                }
                // (a submodel is part of the map)
                if (*name)[0] != b'*' as c_char && !check_or_download(e, name as *const c_char) {
                    return;
                }
                (*d).number += 1;
            }
            xrs_clcb_qw_models_checked();
        }
        SOUND => {
            if (*d).number == 0 {
                Con_Printf(c"Checking sounds...\n".as_ptr());
                (*d).number = 1;
            }
            // (the C had no limit here, and went on in cl.worldmessage when the list is full)
            while (*d).number < MAX_SOUNDS {
                let name = &raw const (*cl).sound_name[(*d).number as usize];
                if (*name)[0] == 0 {
                    break;
                }
                if !check_or_download_in(e, c"sound/%s", name as *const c_char) {
                    return;
                }
                (*d).number += 1;
            }
            xrs_clcb_qw_sounds_checked();
        }
        _ => Con_Printf(c"Unknown download type.\n".as_ptr()),
    }
}

/// QW_CL_RequestNextDownload for the C (the "skins" command)
///
/// # Safety
/// `e` is the C's table (see `Env`).
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_qw_request_next(e: *const Env) {
    request_next(&*e)
}

/// QW_CL_ProcessUserInfo: a player's settings, out of his infostring
///
/// # Safety
/// `e` is the C's table (see `Env`); `slot` is a client number below cl.maxclients.
pub unsafe fn process_userinfo(e: &Env, slot: c_int) {
    let s = e.score(slot);
    let info = &raw const (*s).qw_userinfo as *const c_char;
    InfoString_GetValue(info, c"name".as_ptr(), &raw mut (*s).name as *mut c_char, (*s).name.len());
    let top = info_int::<2048>(info, c"topcolor");
    let bottom = info_int::<2048>(info, c"bottomcolor");
    (*s).colors = top.wrapping_mul(16).wrapping_add(bottom);
    let mut spectator = [0 as c_char; 2];
    InfoString_GetValue(info, c"*spectator".as_ptr(), spectator.as_mut_ptr(), spectator.len());
    (*s).qw_spectator = (spectator[0] != 0) as c_int;
    InfoString_GetValue(info, c"team".as_ptr(), &raw mut (*s).qw_team as *mut c_char, (*s).qw_team.len());
    let skin = &raw mut (*s).qw_skin;
    InfoString_GetValue(info, c"skin".as_ptr(), skin as *mut c_char, (*s).qw_skin.len());
    if (*skin)[0] == 0 {
        strlcpy(skin as *mut c_char, MAX_QPATH, b"base", c"QW_CL_ProcessUserInfo");
    }
}

/// QW_CL_UpdateUserInfo
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn update_userinfo(e: &Env) {
    let slot = e.byte();
    if slot < 0 || slot >= (*e.cl).maxclients {
        Con_Printf(c"svc_updateuserinfo: invalid client slot %i\n".as_ptr(), slot);
        e.long();
        e.string();
        return;
    }
    let s = e.score(slot);
    (*s).qw_userid = e.long();
    let info = e.string();
    strlcpy(&raw mut (*s).qw_userinfo as *mut c_char, (*s).qw_userinfo.len(), info, c"QW_CL_UpdateUserInfo");
    process_userinfo(e, slot);
}

/// a key or value of an infostring, terminated
type Word = MaybeUninit<[c_char; 2048]>;

unsafe fn word(e: &Env, to: &mut Word, func: &CStr) -> *const c_char {
    let to = to.as_mut_ptr() as *mut c_char;
    strlcpy(to, 2048, e.string(), func);
    to
}

/// QW_CL_SetInfo
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn setinfo(e: &Env) {
    let slot = e.byte();
    let (mut key, mut value) = (Word::uninit(), Word::uninit());
    let key = word(e, &mut key, c"QW_CL_SetInfo");
    let value = word(e, &mut value, c"QW_CL_SetInfo");
    if slot < 0 || slot >= (*e.cl).maxclients {
        return Con_Printf(c"svc_setinfo: invalid client slot %i\n".as_ptr(), slot);
    }
    let s = e.score(slot);
    InfoString_SetValue(&raw mut (*s).qw_userinfo as *mut c_char, (*s).qw_userinfo.len(), key, value);
    process_userinfo(e, slot);
}

/// QW_CL_ServerInfo
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn serverinfo(e: &Env) {
    let (mut key, mut value) = (Word::uninit(), Word::uninit());
    let key = word(e, &mut key, c"QW_CL_ServerInfo");
    let value = word(e, &mut value, c"QW_CL_ServerInfo");
    Con_DPrintf(c"SERVERINFO: %s=%s\n".as_ptr(), key, value);
    let info = &raw mut (*e.cl).qw_serverinfo;
    InfoString_SetValue(info as *mut c_char, (*info).len(), key, value);
    (*e.cl).qw_teamplay = info_int::<32>(info as *const c_char, c"teamplay");
}
