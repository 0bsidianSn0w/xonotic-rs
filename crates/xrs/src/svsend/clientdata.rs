// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_send.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! svc_clientdata: what a client's own view and status bar need, besides damage and a forced view angle

use super::edict::{string, Ed, V3};
use super::engine::*;
use super::num::*;
use super::precache::model_index;
use super::stats::{self, Stats};
use super::types::Client;
use super::*;
use crate::sys::sizebuf_t;

const SU_VIEWHEIGHT: u32 = 1;
const SU_IDEALPITCH: u32 = 1 << 1;
const SU_PUNCH1: u32 = 1 << 2;
const SU_VELOCITY1: u32 = 1 << 5;
const SU_ITEMS: u32 = 1 << 9;
const SU_ONGROUND: u32 = 1 << 10;
const SU_INWATER: u32 = 1 << 11;
const SU_WEAPONFRAME: u32 = 1 << 12;
const SU_ARMOR: u32 = 1 << 13;
const SU_WEAPON: u32 = 1 << 14;
const SU_EXTEND1: u32 = 1 << 15;
const SU_PUNCHVEC1: u32 = 1 << 16;
const SU_VIEWZOOM: u32 = 1 << 19;
const SU_EXTEND2: u32 = 1 << 23;

const DEFAULT_VIEWHEIGHT: c_int = 22;

/// The older protocols have the common stats in svc_clientdata itself.
fn has_stats(protocol: c_int) -> bool {
    is_netquake(protocol) || matches!(protocol, PROTOCOL_DARKPLACES5..=PROTOCOL_DARKPLACES1)
}

/// The movement settings for the client's prediction, and the gametype's limits: as float bits
unsafe fn movevars(stats: &mut Stats, gravity: f32) {
    let or = |v: f32, other: f32| if v >= 0.0 { v } else { other };
    let accelerate = sv_accelerate.value;
    // from STAT_MOVEVARS_AIRACCEL_QW_STRETCHFACTOR
    let values = [
        (220, sv_airaccel_qw_stretchfactor.value),
        (221, sv_aircontrol_penalty.value),
        (222, sv_airspeedlimit_nonqw.value),
        (223, sv_airstrafeaccel_qw.value),
        (224, sv_aircontrol_power.value),
        (226, sv_warsowbunny_airforwardaccel.value),
        (227, sv_warsowbunny_accel.value),
        (228, sv_warsowbunny_topspeed.value),
        (229, sv_warsowbunny_turnaccel.value),
        (230, sv_warsowbunny_backtosideratio.value),
        (231, sv_airstopaccelerate.value),
        (232, sv_airstrafeaccelerate.value),
        (233, sv_maxairstrafespeed.value),
        (234, sv_aircontrol.value),
        (235, fraglimit.value),
        (236, timelimit.value),
        // (237, the wall friction, isn't sent)
        (238, sv_friction.value),
        (239, or(sv_waterfriction.value, sv_friction.value)),
        (240, sys_ticrate.value),
        (241, host_timescale.value),
        (242, sv_gravity.value),
        (243, sv_stopspeed.value),
        (244, sv_maxspeed.value),
        // spectators
        (245, sv_maxspeed.value),
        (246, accelerate),
        (247, or(sv_airaccelerate.value, accelerate)),
        (248, or(sv_wateraccelerate.value, accelerate)),
        (249, gravity),
        (250, sv_jumpvelocity.value),
        (251, sv_edgefriction.value),
        (252, sv_maxairspeed.value),
        (253, sv_stepheight.value),
        (254, sv_airaccel_qw.value),
        (255, sv_airaccel_sideways_friction.value),
    ];
    for (i, v) in values {
        stats[i] = v.to_bits() as c_int;
    }
    let flag = |set: c_int, bit: u32| if set != 0 { bit } else { 0 };
    stats[stats::MOVEFLAGS] =
        (0x80000000 | flag(sv_gameplayfix_q2airaccelerate.integer, 1) | flag(sv_gameplayfix_nogravityonground.integer, 2) | flag(sv_gameplayfix_gravityunaffectedbyticrate.integer, 4)) as c_int;
}

/// The stats that are fields of the entity
unsafe fn fill(client: *mut Client, ent: Ed, stats: &mut Stats, viewzoom: c_int) {
    // the runes (serverflags) and the second items field of the mission packs share the bits above the items
    let items = int(*ent.items()) as u32 | (int(*ent.items2()) as u32 & 511) << 23 | (int(*super::edict::global::serverflags()) as u32 & 15) << 28;
    stats.fill(0);
    stats[stats::VIEWHEIGHT] = int((*ent.view_ofs())[2]);
    stats[stats::ITEMS] = items as c_int;
    stats[stats::WEAPONFRAME] = int(*ent.weaponframe());
    stats[stats::ARMOR] = int(*ent.armorvalue());
    stats[stats::WEAPON] = (*client).weaponmodelindex;
    stats[stats::HEALTH] = int(*ent.health());
    stats[stats::AMMO] = int(*ent.currentammo());
    stats[stats::SHELLS] = int(*ent.ammo_shells());
    stats[stats::NAILS] = int(*ent.ammo_nails());
    stats[stats::ROCKETS] = int(*ent.ammo_rockets());
    stats[stats::CELLS] = int(*ent.ammo_cells());
    stats[stats::ACTIVEWEAPON] = int(*ent.weapon());
    stats[stats::VIEWZOOM] = viewzoom;
    // (the secrets and monsters found are counted by messages of the QuakeC)
    stats[stats::TOTALSECRETS] = int(*super::edict::global::total_secrets());
    stats[stats::TOTALMONSTERS] = int(*super::edict::global::total_monsters());
    if sv_qcstats.integer == 0 {
        let gravity = *ent.gravity();
        movevars(stats, if gravity == 0.0 { 1.0 } else { gravity });
    }
}

/// The damage since the last message, and where it came from
unsafe fn write_damage(ent: Ed, out: Out) {
    let (take, save) = (*ent.dmg_take(), *ent.dmg_save());
    if take == 0.0 && save == 0.0 {
        return;
    }
    let other = Ed::of(*ent.dmg_inflictor());
    out.byte(SVC_DAMAGE);
    out.byte(int(save));
    out.byte(int(take));
    for i in 0..3 {
        out.coord(other.middle(i), sv.protocol);
    }
    *ent.dmg_take() = 0.0;
    *ent.dmg_save() = 0.0;
}

/// A new view angle, if the game asks for one. It is not sent again if the packet is lost.
unsafe fn write_angle(ent: Ed, out: Out) {
    let client = host();
    if *ent.fixangle() != 0.0 {
        (*client).fixangle_angles = *ent.angles();
        (*client).fixangle_angles_set = true;
        *ent.fixangle() = 0.0;
    }
    if (*client).fixangle_angles_set {
        out.byte(SVC_SETANGLE);
        for i in 0..3 {
            out.angle((*client).fixangle_angles[i], sv.protocol);
        }
        (*client).fixangle_angles_set = false;
    }
}

/// SV_WriteClientdataToMessage; also fills `stats`
pub(super) unsafe fn write(client: *mut Client, ent: Ed, msg: *mut sizebuf_t, stats: &mut Stats) {
    let out = Out(msg);
    write_damage(ent, out);
    super::physics::set_ideal_pitch();
    write_angle(ent, out);

    // looking up the model is slow, so its number is kept
    let weaponmodel = string(*ent.weaponmodel());
    if !same(weaponmodel, (&raw const (*client).weaponmodel).cast()) {
        strlcpy(&raw mut (*client).weaponmodel, weaponmodel, c"SV_WriteClientdataToMessage");
        (*client).weaponmodelindex = model_index(weaponmodel, 1);
    }

    let protocol = sv.protocol;
    let old = is_netquake(protocol) || matches!(protocol, PROTOCOL_DARKPLACES4..=PROTOCOL_DARKPLACES1);
    let viewzoom = match int(*ent.viewzoom() * 255.0) {
        0 => 255,
        zoom => zoom,
    };
    let (punchangle, punchvector, velocity): (V3, V3, V3) = (*ent.punchangle(), *ent.punchvector(), *ent.velocity());

    let mut bits = 0;
    if int(*ent.flags()) & FL_ONGROUND != 0 {
        bits |= SU_ONGROUND;
    }
    if *ent.waterlevel() >= 2.0 {
        bits |= SU_INWATER;
    }
    if *ent.idealpitch() != 0.0 {
        bits |= SU_IDEALPITCH;
    }
    for i in 0..3 {
        if punchangle[i] != 0.0 {
            bits |= SU_PUNCH1 << i;
        }
        if punchvector[i] != 0.0 && !is_netquake(protocol) {
            bits |= SU_PUNCHVEC1 << i;
        }
        if velocity[i] != 0.0 {
            bits |= SU_VELOCITY1 << i;
        }
    }

    fill(client, ent, stats, viewzoom);
    if has_stats(protocol) {
        if stats[stats::VIEWHEIGHT] != DEFAULT_VIEWHEIGHT {
            bits |= SU_VIEWHEIGHT;
        }
        bits |= SU_ITEMS | SU_WEAPON;
        if stats[stats::WEAPONFRAME] != 0 {
            bits |= SU_WEAPONFRAME;
        }
        if stats[stats::ARMOR] != 0 {
            bits |= SU_ARMOR;
        }
        if viewzoom != 255 && matches!(protocol, PROTOCOL_DARKPLACES5..=PROTOCOL_DARKPLACES2) {
            bits |= SU_VIEWZOOM;
        }
    }
    if bits >= 1 << 16 {
        bits |= SU_EXTEND1;
    }
    if bits >= 1 << 24 {
        bits |= SU_EXTEND2;
    }

    out.byte(SVC_CLIENTDATA);
    out.short(bits as c_int);
    if bits & SU_EXTEND1 != 0 {
        out.byte((bits >> 16) as c_int);
    }
    if bits & SU_EXTEND2 != 0 {
        out.byte((bits >> 24) as c_int);
    }
    if bits & SU_VIEWHEIGHT != 0 {
        out.byte(stats[stats::VIEWHEIGHT]);
    }
    if bits & SU_IDEALPITCH != 0 {
        out.byte(int(*ent.idealpitch()));
    }
    for i in 0..3 {
        if bits & SU_PUNCH1 << i != 0 {
            if is_netquake(protocol) {
                out.byte(int(punchangle[i]));
            } else {
                out.angle16(punchangle[i]);
            }
        }
        if bits & SU_PUNCHVEC1 << i != 0 {
            if old {
                out.coord16(punchvector[i]);
            } else {
                out.float(punchvector[i]);
            }
        }
        if bits & SU_VELOCITY1 << i != 0 {
            if old {
                out.byte(int(velocity[i] * (1.0 / 16.0)));
            } else {
                out.float(velocity[i]);
            }
        }
    }
    if bits & SU_ITEMS != 0 {
        out.long(stats[stats::ITEMS]);
    }
    if protocol == PROTOCOL_DARKPLACES5 {
        write_stats5(out, bits, stats);
    } else if old {
        write_stats_quake(out, bits, stats, protocol);
    }
}

/// the stats in DP5
unsafe fn write_stats5(out: Out, bits: u32, stats: &Stats) {
    if bits & SU_WEAPONFRAME != 0 {
        out.short(stats[stats::WEAPONFRAME]);
    }
    if bits & SU_ARMOR != 0 {
        out.short(stats[stats::ARMOR]);
    }
    for i in [stats::WEAPON, stats::HEALTH, stats::AMMO, stats::SHELLS, stats::NAILS, stats::ROCKETS, stats::CELLS, stats::ACTIVEWEAPON] {
        out.short(stats[i]);
    }
    if bits & SU_VIEWZOOM != 0 {
        out.short(stats[stats::VIEWZOOM].clamp(0, 65535));
    }
}

/// the stats in Quake and up to DP4
unsafe fn write_stats_quake(out: Out, bits: u32, stats: &Stats, protocol: c_int) {
    if bits & SU_WEAPONFRAME != 0 {
        out.byte(stats[stats::WEAPONFRAME]);
    }
    if bits & SU_ARMOR != 0 {
        out.byte(stats[stats::ARMOR]);
    }
    if is_bjp(protocol) {
        out.short(stats[stats::WEAPON]);
    } else {
        out.byte(stats[stats::WEAPON]);
    }
    out.short(stats[stats::HEALTH]);
    for i in [stats::AMMO, stats::SHELLS, stats::NAILS, stats::ROCKETS, stats::CELLS] {
        out.byte(stats[i]);
    }
    let weapon = stats[stats::ACTIVEWEAPON];
    if matches!(gamemode, GAME_HIPNOTIC | GAME_ROGUE | GAME_QUOTH | GAME_NEXUIZ | GAME_VORETOURNAMENT) {
        // the number of the lowest bit, 32 if there is none
        out.byte(weapon.trailing_zeros() as c_int);
    } else {
        out.byte(weapon);
    }
    if bits & SU_VIEWZOOM != 0 {
        // (never set in DP1 and Quake)
        out.byte(stats[stats::VIEWZOOM].clamp(0, 255));
    }
}

/// SV_WriteClientdataToMessage
///
/// # Safety
/// `client` is one of svs.clients, `ent` its entity, `msg` a buffer to write to, `stats` has room for all stats.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_clientdata(client: *mut Client, ent: Ed, msg: *mut sizebuf_t, stats: *mut Stats) {
    write(client, ent, msg, &mut *stats);
}
