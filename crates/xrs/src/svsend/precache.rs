// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_main.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The numbers that stand for models, sounds and particle effects in messages.
//!
//! The names are in sv's arrays in the order they were added, and the first free slot ends them. The C compares them
//! one by one; here the last place of each name is remembered in small hash tables. An entry is only a hint: the name
//! there is compared. Nothing removes a single name, so a hint can't be hidden by an earlier copy of the name; code
//! that writes the arrays itself (a new map, a loaded game) calls `xrs_svsend_forgetnames`.

use super::edict::model_by_index;
use super::engine::*;
use super::num::{same, Out};
use super::types::*;
use super::*;
use crate::sys::model_t;
use core::ffi::{c_char, CStr};
use core::mem::MaybeUninit;
use core::ptr::null;

const HINTS: usize = 2048;

/// Where names were found: by a hash of the name, 0 for nothing
struct Hints([u16; HINTS]);

static mut MODELS: Hints = Hints([0; HINTS]);
static mut SOUNDS: Hints = Hints([0; HINTS]);
static mut EFFECTS: Hints = Hints([0; HINTS]);

/// FNV-1a over the bytes of a name
#[inline(always)]
fn hash(name: &[u8]) -> usize {
    let h = name.iter().fold(0x811c9dc5u32, |h, &b| (h ^ b as u32).wrapping_mul(0x01000193));
    (h ^ h >> 15) as usize % HINTS
}

/// What a search for a name found
enum Found {
    At(c_int),
    /// not there, and this slot is free
    Free(c_int),
    Full,
}

/// Looks for a name in `names[first..limit]`
#[inline(always)]
unsafe fn find(names: *const Name, hints: *mut Hints, name: &CStr, first: c_int, limit: c_int) -> Found {
    let hint = &raw mut (*hints).0[hash(name.to_bytes())];
    let i = *hint as c_int;
    if i >= first && i < limit && same(names.add(i as usize).cast(), name.as_ptr()) {
        return Found::At(i);
    }
    for i in first..limit {
        let slot = names.add(i as usize).cast::<c_char>();
        if *slot == 0 {
            return Found::Free(i);
        }
        if same(slot, name.as_ptr()) {
            *hint = i as u16;
            return Found::At(i);
        }
    }
    Found::Full
}

/// To be called when sv.model_precache, sv.sound_precache or sv.particleeffectname were written by other code.
#[no_mangle]
pub extern "C" fn xrs_svsend_forgetnames() {
    // SAFETY: only the server's thread uses these
    unsafe {
        MODELS = Hints([0; HINTS]);
        SOUNDS = Hints([0; HINTS]);
        EFFECTS = Hints([0; HINTS]);
    }
}

/// Clients of the older protocols learn the names only when they connect.
fn fixed_after_start(protocol: c_int) -> bool {
    is_netquake(protocol) || matches!(protocol, PROTOCOL_DARKPLACES5..=PROTOCOL_DARKPLACES1)
}

/// svc_precache for a new name
unsafe fn announce(number: c_int, name: &CStr) {
    let out = Out(&raw mut sv.reliable_datagram);
    out.byte(SVC_PRECACHE);
    out.short(number);
    out.string(name.as_ptr());
}

/// Loads a new model, or on a thread of its own (that can't use the renderer) only gives it a place: the client's
/// svc_precache loads it then
unsafe fn load(name: *const c_char) -> *mut model_t {
    let parent = if *name == b'*' as c_char { (&raw const sv.worldname).cast() } else { null() };
    if sv.state != SS_LOADING && svs.threaded {
        Mod_FindName(name, parent)
    } else {
        Mod_ForName(name, true, false, parent)
    }
}

/// SV_ModelIndex: mode 0 only looks the name up, 1 adds it with a warning if it is new, 2 adds it
pub(super) unsafe fn model_index(s: *const c_char, mode: c_int) -> c_int {
    if s.is_null() || *s == 0 {
        return 0;
    }
    let mut buffer = MaybeUninit::<Name>::uninit();
    strlcpy(buffer.as_mut_ptr(), s, c"SV_ModelIndex");
    let name = CStr::from_ptr(buffer.as_ptr().cast());
    let limit = if is_quake(sv.protocol) { 256 } else { MAX_MODELS as c_int };
    let i = match find((&raw const sv.model_precache).cast(), &raw mut MODELS, name, 2, limit) {
        Found::At(i) => return i,
        Found::Free(i) => i,
        Found::Full => {
            Con_Printf(c"SV_ModelIndex(\"%s\"): i (%i) == MAX_MODELS (%i)\n".as_ptr(), name.as_ptr(), limit, MAX_MODELS as c_int);
            return 0;
        }
    };
    if mode == 0 {
        Con_Printf(c"SV_ModelIndex(\"%s\"): not precached\n".as_ptr(), name.as_ptr());
        return 0;
    }
    if sv.state != SS_LOADING && fixed_after_start(sv.protocol) {
        Con_Printf(c"SV_ModelIndex(\"%s\"): precache_model can only be done in spawn functions\n".as_ptr(), name.as_ptr());
        return 0;
    }
    if mode == 1 {
        Con_Printf(c"SV_ModelIndex(\"%s\"): not precached (fix your code), precaching anyway\n".as_ptr(), name.as_ptr());
    }
    let slot = &raw mut sv.model_precache[i as usize];
    strlcpy(slot, name.as_ptr(), c"SV_ModelIndex");
    let model = load(slot.cast());
    sv.models[i as usize] = model;
    if sv.state != SS_LOADING {
        announce(i, name);
    }
    i
}

/// SV_ModelIndex
///
/// # Safety
/// The server's structs are set up; `s` is null or a string.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_modelindex(s: *const c_char, precachemode: c_int) -> c_int {
    model_index(s, precachemode)
}

/// SV_SoundIndex: modes as for models
pub(super) unsafe fn sound_index(s: *const c_char, mode: c_int) -> c_int {
    if s.is_null() || *s == 0 {
        return 0;
    }
    let mut buffer = MaybeUninit::<Name>::uninit();
    strlcpy(buffer.as_mut_ptr(), s, c"SV_SoundIndex");
    let name = CStr::from_ptr(buffer.as_ptr().cast());
    let limit = if is_quake(sv.protocol) || sv.protocol == PROTOCOL_NEHAHRABJP { 256 } else { MAX_SOUNDS as c_int };
    let i = match find((&raw const sv.sound_precache).cast(), &raw mut SOUNDS, name, 1, limit) {
        Found::At(i) => return i,
        Found::Free(i) => i,
        Found::Full => {
            Con_Printf(c"SV_SoundIndex(\"%s\"): i (%i) == MAX_SOUNDS (%i)\n".as_ptr(), name.as_ptr(), limit, MAX_SOUNDS as c_int);
            return 0;
        }
    };
    if mode == 0 {
        Con_Printf(c"SV_SoundIndex(\"%s\"): not precached\n".as_ptr(), name.as_ptr());
        return 0;
    }
    if sv.state != SS_LOADING && fixed_after_start(sv.protocol) {
        Con_Printf(c"SV_SoundIndex(\"%s\"): precache_sound can only be done in spawn functions\n".as_ptr(), name.as_ptr());
        return 0;
    }
    if mode == 1 {
        Con_Printf(c"SV_SoundIndex(\"%s\"): not precached (fix your code), precaching anyway\n".as_ptr(), name.as_ptr());
    }
    strlcpy(&raw mut sv.sound_precache[i as usize], name.as_ptr(), c"SV_SoundIndex");
    if sv.state != SS_LOADING {
        // sounds have the upper half of the numbers
        announce(i + 32768, name);
    }
    i
}

/// SV_SoundIndex
///
/// # Safety
/// As `xrs_svsend_modelindex`.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_soundindex(s: *const c_char, precachemode: c_int) -> c_int {
    sound_index(s, precachemode)
}

const TOKEN: usize = 1024;

/// Reads the next line of an effectinfo.txt: how many words it has (up to 16), of which `words` gets the first two.
/// None at the end of the file.
unsafe fn read_line(text: *mut *const c_char, words: &mut [[c_char; TOKEN]; 2]) -> Option<c_int> {
    let token = (&raw const com_token).cast::<c_char>();
    let mut count = 0;
    while COM_ParseToken_Simple(text, true, false, true) && !same(token, c"\n".as_ptr()) {
        if count < 16 {
            // the C copies the other words too: the message about long ones comes from there
            let mut other = MaybeUninit::<[c_char; TOKEN]>::uninit();
            let word = if count < 2 { &raw mut words[count] } else { other.as_mut_ptr() };
            strlcpy(word, token, c"SV_ParticleEffectIndex");
            count += 1;
        }
    }
    (*token != 0).then_some(count as c_int)
}

/// The names of the effects in an effectinfo.txt, added to those there are
unsafe fn read_effects(file: &CStr, data: *const c_char) {
    let mut text = data;
    let mut words = [[0; TOKEN]; 2];
    let mut line = 0;
    while let Some(count) = read_line(&mut text, &mut words) {
        line += 1;
        if count != 2 || !same(words[0].as_ptr(), c"effect".as_ptr()) {
            continue;
        }
        let name = CStr::from_ptr(words[1].as_ptr());
        match find((&raw const sv.particleeffectname).cast(), &raw mut EFFECTS, name, 1, MAX_PARTICLEEFFECTNAME as c_int) {
            Found::At(_) => {}
            Found::Free(i) => strlcpy(&raw mut sv.particleeffectname[i as usize], name.as_ptr(), c"SV_ParticleEffectIndex"),
            Found::Full => {
                Con_Printf(c"%s:%i: too many effects!\n".as_ptr(), file.as_ptr(), line as c_int);
                break;
            }
        }
    }
}

/// Fills sv.particleeffectname: the effects every game has, then those of the game's and the map's files
unsafe fn load_effects() {
    sv.particleeffectnamesloaded = true;
    (&raw mut sv.particleeffectname).write_bytes(0, 1);
    EFFECTS = Hints([0; HINTS]);
    for (i, name) in STANDARD_EFFECTS.iter().enumerate() {
        strlcpy(&raw mut sv.particleeffectname[i], name.as_ptr(), c"SV_ParticleEffectIndex");
    }
    let mut mapfile = MaybeUninit::<Name>::uninit();
    dpsnprintf(mapfile.as_mut_ptr().cast(), MAX_QPATH, c"%s_effectinfo.txt".as_ptr(), (&raw const sv.worldnamenoextension).cast::<c_char>());
    for file in [c"effectinfo.txt", CStr::from_ptr(mapfile.as_ptr().cast())] {
        let mut size = 0;
        let data = FS_LoadFile(file.as_ptr(), tempmempool, true, &mut size);
        if !data.is_null() {
            read_effects(file, data.cast());
            free(data);
        }
    }
}

/// SV_ParticleEffectIndex: 0 for an unknown name
///
/// # Safety
/// The server's structs are set up; `name` is a string.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_particleeffectindex(name: *const c_char) -> c_int {
    if !sv.particleeffectnamesloaded {
        load_effects();
    }
    match find((&raw const sv.particleeffectname).cast(), &raw mut EFFECTS, CStr::from_ptr(name), 1, MAX_PARTICLEEFFECTNAME as c_int) {
        Found::At(i) => i,
        _ => 0,
    }
}

/// SV_GetModelByIndex: null if there is none
///
/// # Safety
/// The server's structs are set up.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_modelbyindex(modelindex: c_int) -> *mut model_t {
    model_by_index(modelindex)
}

/// SV_GetModelFromEdict
///
/// # Safety
/// `ed` is null or an entity of the server.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_modelfromedict(ed: super::edict::Ed) -> *mut model_t {
    ed.model_of()
}

/// standardeffectnames of sv_main.c: EFFECT_NONE and on
const STANDARD_EFFECTS: [&CStr; 36] = [
    c"",
    c"TE_GUNSHOT",
    c"TE_GUNSHOTQUAD",
    c"TE_SPIKE",
    c"TE_SPIKEQUAD",
    c"TE_SUPERSPIKE",
    c"TE_SUPERSPIKEQUAD",
    c"TE_WIZSPIKE",
    c"TE_KNIGHTSPIKE",
    c"TE_EXPLOSION",
    c"TE_EXPLOSIONQUAD",
    c"TE_TAREXPLOSION",
    c"TE_TELEPORT",
    c"TE_LAVASPLASH",
    c"TE_SMALLFLASH",
    c"TE_FLAMEJET",
    c"EF_FLAME",
    c"TE_BLOOD",
    c"TE_SPARK",
    c"TE_PLASMABURN",
    c"TE_TEI_G3",
    c"TE_TEI_SMOKE",
    c"TE_TEI_BIGEXPLOSION",
    c"TE_TEI_PLASMAHIT",
    c"EF_STARDUST",
    c"TR_ROCKET",
    c"TR_GRENADE",
    c"TR_BLOOD",
    c"TR_WIZSPIKE",
    c"TR_SLIGHTBLOOD",
    c"TR_KNIGHTSPIKE",
    c"TR_VORESPIKE",
    c"TR_NEHAHRASMOKE",
    c"TR_NEXUIZPLASMA",
    c"TR_GLOWTRAIL",
    c"SVC_PARTICLE",
];
