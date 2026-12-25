// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), David Knapp (Cloudwalk)
// and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sbar.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The classic status bars (the second half of Sbar_Draw): Quake's and those of its mission packs, both of Nexuiz's,
//! and Zymotic's gauges. Xonotic draws its own HUD in its client program and never gets here.

use super::hud::{env, xrs_sbar_drawnum, xrs_sbar_drawxnum, xrs_sbar_face, xrs_sbar_frags, xrs_sbar_gauge, xrs_sbar_inventory, xrs_sbar_score, Env, STAT_ACTIVEWEAPON, STAT_HEALTH, STAT_ITEMS, STAT_SHELLS};
use super::pics::Pic;
use super::scores::xrs_sbar_miniscoreboard;
use crate::sys::cvar_t;
use crate::v4::c_int as c_int_f32;
use core::ffi::{c_char, c_int};
use core::ptr::{addr_of, null_mut};

// gamemode_t (sbar.c checks them)
const GAME_HIPNOTIC: c_int = 1;
const GAME_ROGUE: c_int = 2;
const GAME_QUOTH: c_int = 3;
const GAME_NEXUIZ: c_int = 5;
const GAME_TRANSFUSION: c_int = 7;
const GAME_GOODVSBAD2: c_int = 8;
const GAME_ZYMOTIC: c_int = 11;
const GAME_DELUXEQUAKE: c_int = 17;
const GAME_VORETOURNAMENT: c_int = 32;
/// cl.gametype
const GAME_COOP: c_int = 0;

const STAT_AMMO: usize = 3;
const STAT_ARMOR: usize = 4;
const STAT_NAILS: usize = STAT_SHELLS + 1;
const STAT_ROCKETS: usize = STAT_SHELLS + 2;

/// the first of the 4 bits for the ammo in use, and of the 3 for armor, which is the best of them
const IT_SHELLS: c_int = 1 << 8;
const IT_ARMOR1: c_int = 1 << 13;
const RIT_SHELLS: c_int = 1 << 7;
const RIT_LAVA_NAILS: c_int = 1 << 26;
const RIT_ARMOR1: c_int = 1 << 23;
const IT_KEY1: c_int = 1 << 17;
const IT_KEY2: c_int = 1 << 18;
const IT_INVULNERABILITY: c_int = 1 << 20;
/// Nexuiz's laser
const NEX_LASER: c_int = 1 << 12;

const SBAR_HEIGHT: c_int = 24;
const MODULATE: c_int = 2;

/// `xrs_sbar_bars_t` of sbar.c: what only the bars use
#[repr(C)]
pub struct Bars {
    lines: *const c_int,
    showscores: *const bool,
    hudselector: *const cvar_t,
    flagstatus_right: *const cvar_t,
    flagstatus_pos: *const cvar_t,
    deathscoreboard: *const cvar_t,
    kicktime: *const cvar_t,
    dmg_time: *const f32,
    dmg_roll: *const f32,
    dmg_pitch: *const f32,
    disc: *const *mut Pic,
    sbar: *const *mut Pic,
    scorebar: *const *mut Pic,
    minimal: *const *mut Pic,
    overlay: *const *mut Pic,
    health: *const *mut Pic,
    ammo: *const [*mut Pic; 4],
    armor: *const [*mut Pic; 3],
    rogue_ammo: *const [*mut Pic; 3],
    /// left1, left2, right, center
    crosshair: [*const *mut Pic; 4],
    /// Sbar_DrawScoreboard
    scoreboard: unsafe extern "C" fn(),
}
unsafe impl Sync for Bars {}

extern "C" {
    static xrs_sbar_bars: Bars;
}

/// a number's color
type Color = [f32; 3];
const GREEN: Color = [0.0, 1.0, 0.0];
const LIGHT_GREEN: Color = [0.2, 1.0, 0.2];
const GRAY: Color = [0.6, 0.7, 0.8];
const YELLOW: Color = [1.0, 1.0, 0.2];
const RED: Color = [0.7, 0.0, 0.0];
const WHITE: Color = [1.0; 3];

/// one of Nexuiz's numbers: 3 digits of 24
unsafe fn number(x: c_int, y: c_int, num: c_int, [r, g, b]: Color) {
    xrs_sbar_drawxnum(x, y, num, 3, 24, r, g, b, 1.0, 0);
}

/// Nexuiz's colors for health and armor
fn rated(num: c_int) -> Color {
    match num {
        201.. => GREEN,
        101.. => LIGHT_GREEN,
        51.. => GRAY,
        26.. => YELLOW,
        _ => RED,
    }
}

/// The picture for the lowest of the bits that is set, from `first` on.
unsafe fn first_of(pics: &[*mut Pic], items: c_int, first: c_int) -> Option<*mut Pic> {
    (0..pics.len()).find(|&i| items & (first << i) != 0).map(|i| pics[i])
}

/// The status bar of the game, or the scoreboard over it.
///
/// # Safety
/// As `xrs_sbar_drawnum`.
#[no_mangle]
pub unsafe extern "C" fn xrs_sbar_bar() {
    let (e, b) = (env(), &*addr_of!(xrs_sbar_bars));
    match *e.gamemode {
        GAME_DELUXEQUAKE => {}
        GAME_NEXUIZ | GAME_VORETOURNAMENT => nexuiz(e, b),
        GAME_ZYMOTIC => zymotic(e, b),
        _ => quake(e, b),
    }
}

/// the scoreboard was asked for, or we are dead
unsafe fn scoreboard_shown(e: &Env, b: &Bars) -> bool {
    *b.showscores || (e.stat(STAT_HEALTH) <= 0 && (*b.deathscoreboard).integer != 0)
}

unsafe fn nexuiz(e: &Env, b: &Bars) {
    let (conwidth, conheight) = ((*e.conwidth).integer, (*e.conheight).integer);
    if scoreboard_shown(e, b) {
        *e.x = (conwidth - 640) / 2;
        *e.y = conheight - 47;
        e.own_size(0, 0, *b.scorebar, (*e.alpha_bg).value);
        (b.scoreboard)();
    } else if *b.lines != 0 && (*b.hudselector).integer == 1 {
        small_bar(e, b, conwidth, conheight);
    } else if *b.lines != 0 {
        large_bar(e, b, conwidth, conheight);
    }
}

/// all weapons the player has; nr 0 is the laser
unsafe fn weapons(e: &Env, draw: impl Fn(c_int, bool)) {
    let (items, active) = (e.stat(STAT_ITEMS), e.stat(STAT_ACTIVEWEAPON));
    for i in 0..8 {
        if items & (1 << i) != 0 {
            draw(i + 1, i + 2 == active);
        }
    }
    if items & NEX_LASER != 0 {
        draw(0, active == 1);
    }
}

/// red and blue flag or key, at the heights of both, red, blue
unsafe fn flags(e: &Env, b: &Bars, conwidth: c_int, y: [c_int; 3]) {
    let items = e.stat(STAT_ITEMS);
    let (red, blue) = (items >> 15 & 3, items >> 17 & 3);
    let x = if (*b.flagstatus_right).integer != 0 { conwidth - 10 - *e.x - 64 } else { 10 - *e.x };
    if red == 3 && blue == 3 {
        // only in Key Hunt
        e.draw(x, y[0], (*e.items)[14]);
        return;
    }
    if red != 0 {
        e.draw(x, y[1], (*e.items)[red as usize + 10]);
    }
    if blue != 0 {
        e.draw(x, y[2], (*e.items)[blue as usize + 14]);
    }
}

/// sbar_hudselector 1
unsafe fn small_bar(e: &Env, b: &Bars, conwidth: c_int, conheight: c_int) {
    *e.x = (conwidth - 320) / 2;
    *e.y = conheight - 24 - 16;
    let alpha = (*e.alpha_fg).value;
    let cl = &*e.cl;

    // weapons get darker a while after switching
    let fade = (3.2 - 2.0 * (cl.time - cl.weapontime as f64)) as f32;
    let fade = if fade as f64 >= 0.7 {
        if fade < 1.0 {
            fade
        } else {
            1.0
        }
    } else {
        0.7
    };
    weapons(e, |nr, active| {
        let light = if active { 1.0 } else { 0.6 };
        let gray = light as f32;
        let (left, top) = ((conwidth - 32 * 9) as f64 * 0.5 + (32 * nr) as f64, conheight - 12);
        (e.pic)(left as f32, top as f32, (*e.weapons)[0][nr as usize], 32.0, 12.0, gray, gray, gray, (light * fade as f64 * alpha as f64) as f32, 0);
        // 1 to 9
        let text = [b'1' as c_char + nr as c_char, 0];
        (e.string)((left + 2.0) as f32, (top + 2) as f32, text.as_ptr(), 0, 8.0, 8.0, 1.0, 1.0, 0.0, alpha, 0, null_mut(), true, *e.fonts);
    });

    let pos = (*b.flagstatus_pos).value;
    let height = |above: f32| c_int_f32((conheight - *e.y) as f32 - (pos + above));
    flags(e, b, conwidth, [height(128.0), height(64.0), height(128.0)]);

    let icon = |x: c_int, pic: *mut Pic| (e.pic)((*e.x + x) as f32, *e.y as f32, pic, 24.0, 24.0, 1.0, 1.0, 1.0, alpha, 0);
    let (armor, health, ammo) = (e.stat(STAT_ARMOR), e.stat(STAT_HEALTH), e.stat(STAT_AMMO));
    if armor > 0 {
        icon(72, (*b.armor)[0]);
        number(0, 0, armor, rated(armor));
    }
    if health != 0 {
        icon(184, *b.health);
        number(112, 0, health, rated(health));
    }
    let kind = first_of(&*b.ammo, e.stat(STAT_ITEMS), IT_SHELLS);
    if kind.is_some() || ammo != 0 {
        if let Some(pic) = kind {
            icon(296, pic);
        }
        number(224, 0, ammo, if ammo > 10 { GRAY } else { RED });
    }

    if *e.x + 320 + 160 <= conwidth {
        xrs_sbar_miniscoreboard(*e.x + 320, *e.y);
    }
    if *e.x > 0 {
        // at most 8 for a 640x480 console: 320 + 2 * (144 + 16) = 640
        xrs_sbar_score(16);
    }
}

unsafe fn large_bar(e: &Env, b: &Bars, conwidth: c_int, conheight: c_int) {
    *e.x = (conwidth - 640) / 2;
    *e.y = conheight - 47;
    let alpha = (*e.alpha_fg).value;
    let cl = &*e.cl;

    // weapons disappear a while after switching
    let fade = (3.0 - 2.0 * (cl.time - cl.weapontime as f64)) as f32;
    if fade > 0.0 {
        let fade = fade.min(1.0);
        weapons(e, |nr, active| {
            let gray = if active { 1.0 } else { 0.6 };
            const SCALE: f32 = 0.4;
            (e.pic)(conwidth as f32 - 310.0 * SCALE, 110.0 * SCALE * nr as f32 + 10.0, (*e.weapons)[0][nr as usize], 300.0 * SCALE, 100.0 * SCALE, gray, gray, 1.0, fade * alpha, 0);
        });
    }

    let inventory = *b.lines > 24;
    e.own_size(0, 0, if inventory { *b.sbar } else { *b.minimal }, alpha);
    flags(e, b, conwidth, [-179, -117, -177]);

    let (armor, health, ammo) = (e.stat(STAT_ARMOR), e.stat(STAT_HEALTH), e.stat(STAT_AMMO));
    number(340 - 3 * 24, 12, armor, GRAY);
    // blinks if low
    let blink = health <= 25 && cl.time - crate::msg::write::c_int_f64(cl.time) as f64 > 0.5;
    number(154 - 3 * 24, 12, health, if health > 100 { WHITE } else if blink { RED } else { GRAY });
    // the laser needs none
    if e.stat(STAT_ACTIVEWEAPON) != 12 {
        if let Some(pic) = first_of(&*b.ammo, e.stat(STAT_ITEMS), IT_SHELLS) {
            e.draw(519, 0, pic);
        }
        number(519 - 3 * 24, 12, ammo, if ammo <= 10 { RED } else { GRAY });
    }

    if inventory {
        (e.pic)(*e.x as f32, *e.y as f32, *b.overlay, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, MODULATE);
    }
    if *e.x + 600 + 160 <= conwidth {
        xrs_sbar_miniscoreboard(*e.x + 600, *e.y);
    }
    if *e.x > 0 {
        // 16 to the right: the console is 800 wide, and the bar's picture is in the way of a fourth team
        xrs_sbar_score(-16);
    }
}

/// gauges around the crosshair, which shake when hit
unsafe fn zymotic(e: &Env, b: &Bars) {
    const SCALE: f32 = 64.0 / 256.0;
    const BACK: [f32; 4] = [0.3, 0.3, 0.3, 1.0];
    let time = *b.dmg_time;
    let kick = |by: f32| if time > 0.0 { time / (*b.kicktime).value * by * 10.0 * SCALE } else { 0.0 };
    *e.x = c_int_f32(((*e.conwidth).integer as f32 - 256.0 * SCALE) / 2.0 + kick(*b.dmg_roll));
    *e.y = c_int_f32(((*e.conheight).integer as f32 - 256.0 * SCALE) / 2.0 + kick(*b.dmg_pitch));
    let (x, y) = (*e.x as f32, *e.y as f32);
    let part = |i: usize, most: f64| (e.stat(i) as f64 * (1.0 / most)) as f32;
    let [left1, left2, right, center] = b.crosshair.map(|p| *p);
    let ammo = [[0.8, 0.8, 0.0, 1.0], [0.8, 0.5, 0.0, 1.0], BACK];
    let gauge = |at: [f32; 2], pic, height: f32, range: [f32; 2], c1, c2, colors| {
        xrs_sbar_gauge(x + at[0] * SCALE, y + at[1] * SCALE, pic, 64.0 * SCALE, height * SCALE, range[0] * SCALE, range[1] * SCALE, c1, c2, colors, 0);
    };
    gauge([16.0, 48.0], left1, 80.0, [78.0, -66.0], part(STAT_AMMO, 200.0), part(STAT_SHELLS, 200.0), &ammo);
    gauge([16.0, 128.0], left2, 80.0, [68.0, -66.0], part(STAT_NAILS, 200.0), part(STAT_ROCKETS, 200.0), &ammo);
    gauge([176.0, 48.0], right, 160.0, [148.0, -136.0], part(STAT_ARMOR, 300.0), part(STAT_HEALTH, 300.0), &[[0.0, 0.5, 1.0, 1.0], [1.0, 0.0, 0.0, 1.0], BACK]);
    (e.pic)(x + 120.0 * SCALE, y + 120.0 * SCALE, center, 16.0 * SCALE, 16.0 * SCALE, 1.0, 1.0, 1.0, 1.0, 0);
}

unsafe fn quake(e: &Env, b: &Bars) {
    let (conwidth, conheight) = ((*e.conwidth).integer, (*e.conheight).integer);
    let game = *e.gamemode;
    let cl = &*e.cl;
    *e.x = (conwidth - 320) / 2;
    *e.y = conheight - SBAR_HEIGHT;

    if *b.lines > 24 {
        if game != GAME_GOODVSBAD2 {
            xrs_sbar_inventory();
        }
        if cl.islocalgame == 0 && game != GAME_TRANSFUSION {
            xrs_sbar_frags();
        }
    }
    if scoreboard_shown(e, b) {
        if game != GAME_GOODVSBAD2 {
            e.own_size(0, 0, *b.scorebar, (*e.alpha_bg).value);
        }
        (b.scoreboard)();
        return;
    }
    if *b.lines == 0 {
        return;
    }
    e.own_size(0, 0, *b.sbar, (*e.alpha_bg).value);
    let items = e.stat(STAT_ITEMS);
    if game == GAME_HIPNOTIC || game == GAME_QUOTH {
        for (key, y, pic) in [(IT_KEY1, 3, 0), (IT_KEY2, 12, 1)] {
            if items & key != 0 {
                e.draw(209, y, (*e.items)[pic]);
            }
        }
    }

    if game != GAME_GOODVSBAD2 {
        if items & IT_INVULNERABILITY != 0 {
            xrs_sbar_drawnum(24, 0, 666, 3, 1);
            e.draw(0, 0, *b.disc);
        } else {
            let armor = e.stat(STAT_ARMOR);
            xrs_sbar_drawnum(24, 0, armor, 3, (armor <= 25) as c_int);
            let first = if game == GAME_ROGUE { RIT_ARMOR1 } else { IT_ARMOR1 };
            if let Some(i) = (0..3).rev().find(|i| items & (first << i) != 0) {
                e.draw(0, 0, (*b.armor)[i]);
            }
        }
    }
    xrs_sbar_face(conheight - SBAR_HEIGHT);
    let health = e.stat(STAT_HEALTH);
    xrs_sbar_drawnum(136, 0, health, 3, (health <= 25) as c_int);

    let kind = if game == GAME_ROGUE {
        first_of(&*b.ammo, items, RIT_SHELLS).or(first_of(&*b.rogue_ammo, items, RIT_LAVA_NAILS))
    } else {
        first_of(&*b.ammo, items, IT_SHELLS)
    };
    if let Some(pic) = kind {
        e.draw(224, 0, pic);
    }
    let ammo = e.stat(STAT_AMMO);
    xrs_sbar_drawnum(248, 0, ammo, 3, (ammo <= 10) as c_int);

    // in any multiplayer game
    if cl.islocalgame == 0 || cl.gametype != GAME_COOP {
        if game == GAME_TRANSFUSION {
            xrs_sbar_miniscoreboard(0, 0);
        } else {
            xrs_sbar_miniscoreboard(*e.x + 324, conheight - 8 * 8);
        }
        xrs_sbar_score(24);
    }
}
