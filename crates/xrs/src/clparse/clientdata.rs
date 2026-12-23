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

//! The player's own state: svc_clientdata, and what the status bar wants to know about changed items.

use super::env::*;
use crate::sys::gamemode_t::{GAME_HIPNOTIC, GAME_NEXUIZ, GAME_QUOTH, GAME_ROGUE, GAME_VORETOURNAMENT};
use core::ffi::c_int;

// STAT_* of qstats.h (cl_parse.c asserts them)
pub const HEALTH: usize = 0;
pub const WEAPON: usize = 2;
pub const AMMO: usize = 3;
pub const ARMOR: usize = 4;
pub const WEAPONFRAME: usize = 5;
pub const SHELLS: usize = 6;
pub const NAILS: usize = 7;
pub const ROCKETS: usize = 8;
pub const CELLS: usize = 9;
pub const ACTIVEWEAPON: usize = 10;
pub const SECRETS: usize = 13;
pub const MONSTERS: usize = 14;
pub const ITEMS: usize = 15;
pub const VIEWHEIGHT: usize = 16;
pub const VIEWZOOM: usize = 21;

const SU_VIEWHEIGHT: c_int = 1 << 0;
const SU_IDEALPITCH: c_int = 1 << 1;
const SU_PUNCH1: c_int = 1 << 2;
const SU_VELOCITY1: c_int = 1 << 5;
const SU_ITEMS: c_int = 1 << 9;
const SU_ONGROUND: c_int = 1 << 10;
const SU_INWATER: c_int = 1 << 11;
const SU_WEAPONFRAME: c_int = 1 << 12;
const SU_ARMOR: c_int = 1 << 13;
const SU_WEAPON: c_int = 1 << 14;
const SU_EXTEND1: c_int = 1 << 15;
const SU_PUNCHVEC1: c_int = 1 << 16;
const SU_VIEWZOOM: c_int = 1 << 19;
const SU_EXTEND2: c_int = 1 << 23;

/// CL_ParseClientdata
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn parse(e: &Env) {
    // nothing in here calls the engine
    let cl = &mut *e.cl;
    let protocol = e.protocol();
    let quake = is_quake(protocol);
    let to_dp4 = matches!(protocol, DP4..=DP1);
    // before DP6 the stats that everyone needs are part of this message
    let with_stats = quake || to_dp4 || protocol == DP5;

    cl.mpunchangle[1] = cl.mpunchangle[0];
    cl.mpunchvector[1] = cl.mpunchvector[0];
    cl.mvelocity[1] = cl.mvelocity[0];
    cl.mviewzoom[1] = cl.mviewzoom[0];
    if with_stats {
        cl.stats[VIEWHEIGHT] = 22; // DEFAULT_VIEWHEIGHT
        cl.stats[ITEMS] = 0;
        cl.stats[VIEWZOOM] = 255;
    }
    cl.idealpitch = 0.0;
    cl.mpunchangle[0] = [0.0; 3];
    cl.mpunchvector[0] = [0.0; 3];
    cl.mvelocity[0] = [0.0; 3];

    let mut bits = e.ushort();
    if bits & SU_EXTEND1 != 0 {
        bits |= e.byte() << 16;
    }
    if bits & SU_EXTEND2 != 0 {
        bits |= e.byte() << 24;
    }
    let has = |bit: c_int| bits & bit != 0;

    if has(SU_VIEWHEIGHT) {
        cl.stats[VIEWHEIGHT] = e.char();
    }
    if has(SU_IDEALPITCH) {
        cl.idealpitch = e.char() as f32;
    }
    for i in 0..3 {
        if has(SU_PUNCH1 << i) {
            cl.mpunchangle[0][i] = if quake { e.char() as f32 } else { e.angle16() };
        }
        if has(SU_PUNCHVEC1 << i) {
            cl.mpunchvector[0][i] = if to_dp4 { e.short() as f32 } else { e.float() };
        }
        if has(SU_VELOCITY1 << i) {
            cl.mvelocity[0][i] = if quake || to_dp4 { (e.char() * 16) as f32 } else { e.float() };
        }
    }

    // hipnotic demos don't have this bit set but should
    if has(SU_ITEMS) || with_stats {
        cl.stats[ITEMS] = e.long();
    }
    cl.onground = has(SU_ONGROUND);
    cl.inwater = has(SU_INWATER);

    if protocol == DP5 {
        cl.stats[WEAPONFRAME] = if has(SU_WEAPONFRAME) { e.short() } else { 0 };
        cl.stats[ARMOR] = if has(SU_ARMOR) { e.short() } else { 0 };
        cl.stats[WEAPON] = if has(SU_WEAPON) { e.short() } else { 0 };
        for stat in [HEALTH, AMMO, SHELLS, NAILS, ROCKETS, CELLS] {
            cl.stats[stat] = e.short();
        }
        cl.stats[ACTIVEWEAPON] = e.ushort();
    } else if with_stats {
        cl.stats[WEAPONFRAME] = if has(SU_WEAPONFRAME) { e.byte() } else { 0 };
        cl.stats[ARMOR] = if has(SU_ARMOR) { e.byte() } else { 0 };
        cl.stats[WEAPON] = match has(SU_WEAPON) {
            true if matches!(protocol, BJP | BJP2 | BJP3) => e.ushort(),
            true => e.byte(),
            false => 0,
        };
        cl.stats[HEALTH] = e.short();
        for stat in [AMMO, SHELLS, NAILS, ROCKETS, CELLS] {
            cl.stats[stat] = e.byte();
        }
        let weapon = e.byte();
        const BY_NUMBER: [c_int; 5] = [GAME_HIPNOTIC as c_int, GAME_ROGUE as c_int, GAME_QUOTH as c_int, GAME_NEXUIZ as c_int, GAME_VORETOURNAMENT as c_int];
        // (Other shifts are undefined in the C. As built by gcc for x86: the low bits of a number from 32 on, and 0 at the
        // end of the message.)
        cl.stats[ACTIVEWEAPON] = match weapon {
            0.. if BY_NUMBER.contains(&*e.gamemode) => 1i32.wrapping_shl(weapon as u32),
            -1 if BY_NUMBER.contains(&*e.gamemode) => 0,
            _ => weapon,
        };
    }

    if has(SU_VIEWZOOM) {
        cl.stats[VIEWZOOM] = if matches!(protocol, DP2 | DP3 | DP4) { e.byte() } else { e.ushort() };
    }
    cl.mviewzoom[0] = cl.stats[VIEWZOOM].max(2) as f32 * (1.0 / 255.0);
}

/// CL_UpdateItemsAndWeapon: notes when an item was picked up and when the weapon changed
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn update_items(e: &Env) {
    let cl = &mut *e.cl;
    let items = cl.stats[ITEMS];
    let mut new = items & !cl.olditems;
    while new != 0 {
        cl.item_gettime[new.trailing_zeros() as usize] = cl.time as f32;
        new &= new - 1;
    }
    cl.olditems = items;
    if cl.activeweapon != cl.stats[ACTIVEWEAPON] {
        cl.weapontime = cl.time as f32;
    }
    cl.activeweapon = cl.stats[ACTIVEWEAPON];
}

/// QW_CL_ParseNails: 6 bytes each, 12 bits per coordinate. Those that don't fit in cl.qw_nails are read all the same.
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn nails(e: &Env) {
    let cl = &mut *e.cl;
    for _ in 0..e.byte() {
        let b: [c_int; 6] = core::array::from_fn(|_| e.byte() & 255);
        let Some(nail) = cl.qw_nails.get_mut(cl.qw_num_nails as usize) else { continue };
        cl.qw_num_nails += 1;
        *nail = [
            (((b[0] + ((b[1] & 15) << 8)) << 1) - 4096) as f32,
            ((((b[1] >> 4) + (b[2] << 4)) << 1) - 4096) as f32,
            (((b[3] + ((b[4] & 15) << 8)) << 1) - 4096) as f32,
            (-360 * (b[4] >> 4) / 16) as f32,
            (360 * b[5] / 256) as f32,
            0.0,
        ];
    }
}
