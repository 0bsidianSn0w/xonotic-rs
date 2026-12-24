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

//! 2D drawing: pictures by name, the shapes made of them, font settings, and the classic HUD (engine/gl_draw.c and
//! The classic HUD: numbers, inventory, frags, face, gauges, and the score and clock next to the status bar. The bars
//! themselves are in `bars`; loading, the cvars and the overlays between levels stay in sbar.c.
//!
//! Where the C would index outside its tables on strange state (an item picked up in the future, a view entity that is
//! no player) this draws the first flash picture, or nothing.

use super::pics::Pic;
use super::scores::{self, is_team_match};
use crate::msg::write::c_int_f64;
use crate::sys::{client_state_t, cvar_t, dp_font_t, scoreboard_t};
use crate::v4::c_int as c_int_f32;
use crate::vmstr::libc::qsort;
use core::ffi::{c_char, c_int, c_void};
use core::ptr::{addr_of, null_mut};

pub const MAX_SCOREBOARD: usize = 255;

// gamemode_t (sbar.c checks them)
const GAME_HIPNOTIC: c_int = 1;
const GAME_ROGUE: c_int = 2;
const GAME_QUOTH: c_int = 3;

// indices into cl.stats
pub const STAT_HEALTH: usize = 0;
pub const STAT_SHELLS: usize = 6;
pub const STAT_ACTIVEWEAPON: usize = 10;
pub const STAT_TOTALSECRETS: usize = 11;
pub const STAT_TOTALMONSTERS: usize = 12;
pub const STAT_SECRETS: usize = 13;
pub const STAT_MONSTERS: usize = 14;
pub const STAT_ITEMS: usize = 15;
pub const STAT_TIMELIMIT: usize = 236;

const IT_SHOTGUN: c_int = 1;
const IT_INVISIBILITY: c_int = 1 << 19;
const IT_INVULNERABILITY: c_int = 1 << 20;
const IT_QUAD: c_int = 1 << 22;
const RIT_LAVA_NAILGUN: c_int = 4096;
const HIT_PROXIMITY_GUN: c_int = 1 << 16;

/// xrs_sbar_env_t of sbar.c: its state, the pictures, and the functions of gl_draw.c
#[repr(C)]
pub struct Env {
    pub cl: *mut client_state_t,
    pub gamemode: *const c_int,
    pub protocol: *const c_int,
    pub teamplay: *const c_int,
    pub conwidth: *const cvar_t,
    pub conheight: *const cvar_t,
    pub alpha_fg: *const cvar_t,
    pub alpha_bg: *const cvar_t,
    pub miniscoreboard_size: *const cvar_t,
    pub scorerank: *const cvar_t,
    pub gametime: *const cvar_t,
    /// where the status bar is
    pub x: *mut c_int,
    pub y: *mut c_int,
    pub fragsort: *mut [c_int; MAX_SCOREBOARD],
    pub scoreboardlines: *mut c_int,
    pub teams: *mut [scoreboard_t; MAX_SCOREBOARD],
    pub teamsort: *mut [c_int; MAX_SCOREBOARD],
    pub teamlines: *mut c_int,
    pub pants: *const [[u8; 3]; 16],
    pub shirt: *const [[u8; 3]; 16],
    pub fonts: *const *mut dp_font_t,
    nums: *const [[*mut Pic; 11]; 2],
    pub weapons: *const [[*mut Pic; 9]; 7],
    pub items: *const [*mut Pic; 32],
    sigil: *const [*mut Pic; 4],
    faces: *const [[*mut Pic; 2]; 5],
    /// invisible, quad, invulnerable, invisible and invulnerable
    face_powerup: [*const *mut Pic; 4],
    ibar: *const *mut Pic,
    colon: *const *mut Pic,
    pub ranking: *const *mut Pic,
    rogue_invbar: *const [*mut Pic; 2],
    rogue_weapons: *const [*mut Pic; 5],
    rogue_items: *const [*mut Pic; 2],
    rogue_teambord: *const *mut Pic,
    hipnotic_weapons: *const [[*mut Pic; 5]; 7],
    hipnotic_items: *const [*mut Pic; 2],
    hipnotic_bits: *const [c_int; 4],
    pub pic: unsafe extern "C" fn(x: f32, y: f32, pic: *mut Pic, w: f32, h: f32, r: f32, g: f32, b: f32, a: f32, flags: c_int),
    pub fill: unsafe extern "C" fn(x: f32, y: f32, w: f32, h: f32, r: f32, g: f32, b: f32, a: f32, flags: c_int),
    superpic: SuperPicFn,
    pub string: unsafe extern "C" fn(x: f32, y: f32, text: *const c_char, maxlen: usize, w: f32, h: f32, r: f32, g: f32, b: f32, a: f32, flags: c_int, outcolor: *mut c_int, ignorecolors: bool, font: *const dp_font_t) -> f32,
    pub text_width: unsafe extern "C" fn(text: *const c_char, maxlen: usize, w: f32, h: f32, ignorecolors: bool, font: *const dp_font_t) -> f32,
    is_loaded: unsafe extern "C" fn(*mut Pic) -> bool,
    pub snprintf: unsafe extern "C" fn(*mut c_char, usize, *const c_char, ...) -> c_int,
}
unsafe impl Sync for Env {}

type SuperPicFn = unsafe extern "C" fn(
    x: f32, y: f32, pic: *mut Pic, w: f32, h: f32, //
    s1: f32, t1: f32, r1: f32, g1: f32, b1: f32, a1: f32, s2: f32, t2: f32, r2: f32, g2: f32, b2: f32, a2: f32, //
    s3: f32, t3: f32, r3: f32, g3: f32, b3: f32, a3: f32, s4: f32, t4: f32, r4: f32, g4: f32, b4: f32, a4: f32, flags: c_int,
);

extern "C" {
    static xrs_sbar_env: Env;
}

#[inline(always)]
pub fn env() -> &'static Env {
    // SAFETY: a constant of sbar.c
    unsafe { &*addr_of!(xrs_sbar_env) }
}

impl Env {
    pub unsafe fn font_sbar(&self) -> *const dp_font_t {
        (*self.fonts).add(2)
    }
    pub unsafe fn stat(&self, i: usize) -> c_int {
        (*self.cl).stats[i]
    }
    /// the player list, as long as it really is
    pub unsafe fn scores(&self) -> &'static [scoreboard_t] {
        let cl = self.cl;
        if (*cl).scores.is_null() || (*cl).maxclients <= 0 {
            return &[];
        }
        core::slice::from_raw_parts((*cl).scores, ((*cl).maxclients as usize).min(MAX_SCOREBOARD))
    }
    /// a picture in its own size, relative to the status bar
    pub unsafe fn own_size(&self, x: c_int, y: c_int, pic: *mut Pic, alpha: f32) {
        (self.pic)((*self.x + x) as f32, (*self.y + y) as f32, pic, 0.0, 0.0, 1.0, 1.0, 1.0, alpha, 0);
    }
    /// Sbar_DrawPic
    pub unsafe fn draw(&self, x: c_int, y: c_int, pic: *mut Pic) {
        self.own_size(x, y, pic, (*self.alpha_fg).value);
    }
    /// Sbar_DrawCharacter
    unsafe fn character(&self, x: c_int, y: c_int, c: u8) {
        let text = [c as c_char, 0];
        (self.string)((*self.x + x + 4) as f32, (*self.y + y) as f32, text.as_ptr(), 0, 8.0, 8.0, 1.0, 1.0, 1.0, (*self.alpha_fg).value, 0, null_mut(), true, self.font_sbar());
    }
    /// Sbar_DrawString
    unsafe fn text(&self, x: c_int, y: c_int, text: *const c_char) {
        (self.string)((*self.x + x) as f32, (*self.y + y) as f32, text, 0, 8.0, 8.0, 1.0, 1.0, 1.0, (*self.alpha_fg).value, 0, null_mut(), false, self.font_sbar());
    }
    /// two stripes in a player's colors, `h` high each
    pub unsafe fn colors(&self, colors: c_int, x: f32, y: [f32; 2], w: f32, h: [f32; 2]) {
        let rows = [&(*self.pants)[((colors & 0xf0) >> 4) as usize], &(*self.shirt)[(colors & 0xf) as usize]];
        for i in 0..2 {
            let [r, g, b] = rows[i].map(|c| c as f32 * (1.0 / 255.0));
            (self.fill)(x, y[i], w, h[i], r, g, b, (*self.alpha_fg).value, 0);
        }
    }
}

/// a number as text, right-aligned in at least `width` characters
struct Number {
    text: [u8; 16],
    start: usize,
}

impl Number {
    /// "%*i", or with `zeros` "%0*i"; `width` up to 15
    fn new(num: c_int, width: usize, zeros: bool) -> Number {
        let mut n = Number { text: [b' '; 16], start: 16 };
        let mut v = num.unsigned_abs();
        loop {
            n.push(b'0' + (v % 10) as u8);
            v /= 10;
            if v == 0 {
                break;
            }
        }
        if zeros {
            while 16 - n.start + usize::from(num < 0) < width {
                n.push(b'0');
            }
        }
        if num < 0 {
            n.push(b'-');
        }
        while 16 - n.start < width {
            n.push(b' ');
        }
        n
    }
    fn push(&mut self, c: u8) {
        self.start -= 1;
        self.text[self.start] = c;
    }
    fn bytes(&self) -> &[u8] {
        &self.text[self.start..]
    }
}

/// The digits of `num` that fit into `digits` places, right-aligned; calls `f` with the place (in digits from the left)
/// and the index into sb_nums.
unsafe fn each_digit(num: c_int, digits: c_int, zeros: bool, mut f: impl FnMut(c_int, usize)) {
    let n = Number::new(num, if zeros { digits.clamp(0, 15) as usize } else { 0 }, zeros);
    let s = n.bytes();
    let shift = digits - s.len() as c_int;
    let s = &s[(-shift).clamp(0, s.len() as c_int) as usize..];
    for (i, &c) in s.iter().enumerate() {
        // 10 is the minus sign
        f(shift.max(0) + i as c_int, if c == b'-' { 10 } else { (c - b'0') as usize });
    }
}

/// Sbar_DrawNum: big digits, `red` for the alternative set
///
/// # Safety
/// Main thread, with the C's HUD state set up, as everything here.
#[no_mangle]
pub unsafe extern "C" fn xrs_sbar_drawnum(x: c_int, y: c_int, num: c_int, digits: c_int, red: c_int) {
    let e = env();
    each_digit(num, digits, false, |place, frame| e.draw(x + place * 24, y, (*e.nums)[usize::from(red != 0)][frame]));
}

/// Sbar_DrawXNum: digits of any size and color; a negative `digits` means leading zeros
///
/// # Safety
/// As `xrs_sbar_drawnum`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_sbar_drawxnum(x: c_int, y: c_int, num: c_int, digits: c_int, lettersize: c_int, r: f32, g: f32, b: f32, a: f32, flags: c_int) {
    let e = env();
    let size = lettersize as f32;
    each_digit(num, digits.wrapping_abs(), digits < 0, |place, frame| {
        (e.pic)((*e.x + x + place * lettersize) as f32, (*e.y + y) as f32, (*e.nums)[0][frame], size, size, r, g, b, a * (*e.alpha_fg).value, flags);
    });
}

/// Which picture of a weapon: 0 owned, 1 active, 2-6 the flashes of the first second after picking it up
/// (`age` in tenths of a second).
fn weapon_frame(age: c_int, active: bool) -> usize {
    if age >= 10 {
        usize::from(active)
    } else {
        (age % 5 + 2).max(2) as usize
    }
}

/// Sbar_DrawInventory
///
/// # Safety
/// As `xrs_sbar_drawnum`.
#[no_mangle]
pub unsafe extern "C" fn xrs_sbar_inventory() {
    let e = env();
    let cl = &*e.cl;
    let game = *e.gamemode;
    let hipnotic = game == GAME_HIPNOTIC || game == GAME_QUOTH;
    let (items, active) = (e.stat(STAT_ITEMS), e.stat(STAT_ACTIVEWEAPON));

    let bar = if game == GAME_ROGUE { (*e.rogue_invbar)[usize::from(active < RIT_LAVA_NAILGUN)] } else { *e.ibar };
    e.own_size(0, -24, bar, (*e.alpha_bg).value);

    for i in 0..7 {
        let bit = IT_SHOTGUN << i;
        if items & bit != 0 {
            let age = cl.time - cl.item_gettime[i] as f64;
            let age = c_int_f64(if 0.0 > age { 0.0 } else { age } * 10.0);
            e.draw(i as c_int * 24, -16, (*e.weapons)[weapon_frame(age, active == bit)][i]);
        }
    }

    if hipnotic {
        let mut grenadeflashing = false;
        for i in 0..4 {
            let bit = (*e.hipnotic_bits)[i];
            if items & (1 << bit) == 0 {
                continue;
            }
            let time = cl.item_gettime[bit as usize & 31];
            let time = if 0.0 > time { 0.0 } else { time };
            let frame = weapon_frame(c_int_f64((cl.time - time as f64) * 10.0), active == 1 << bit);
            let pics = &(*e.hipnotic_weapons)[frame];
            match i {
                // the grenade launcher and the proximity gun share a place
                2 => {
                    if items & HIT_PROXIMITY_GUN != 0 && frame != 0 {
                        grenadeflashing = true;
                        e.draw(96, -16, pics[2]);
                    }
                }
                3 => {
                    if items & (IT_SHOTGUN << 4) == 0 {
                        e.draw(96, -16, pics[4]);
                    } else if !grenadeflashing {
                        e.draw(96, -16, pics[3]);
                    }
                }
                _ => e.draw(176 + i as c_int * 24, -16, pics[i]),
            }
        }
    }

    // the powered up weapon
    if game == GAME_ROGUE && active >= RIT_LAVA_NAILGUN {
        for i in 0..5 {
            if active == RIT_LAVA_NAILGUN << i {
                e.draw((i as c_int + 2) * 24, -16, (*e.rogue_weapons)[i]);
            }
        }
    }

    // ammo counts, in the small brown digits of the font
    for i in 0..4 {
        let count = Number::new(e.stat(STAT_SHELLS + i), 4, false);
        for (k, &c) in count.bytes()[..4].iter().enumerate() {
            if c != b' ' {
                e.character((6 * i + k) as c_int * 8 - 2, -24, 18 + c - b'0');
            }
        }
    }

    let has = |bit: usize| items as u32 & (1 << bit) != 0;
    for i in 0..6 {
        // hipnotic draws the keys elsewhere
        if has(17 + i) && (!hipnotic || i > 1) {
            e.draw(192 + i as c_int * 16, -16, (*e.items)[i]);
        }
    }
    if hipnotic {
        for i in 0..2 {
            if has(24 + i) {
                e.draw(288 + i as c_int * 16, -16, (*e.hipnotic_items)[i]);
            }
        }
    }
    if game == GAME_ROGUE {
        for i in 0..2 {
            if has(29 + i) {
                e.draw(288 + i as c_int * 16, -16, (*e.rogue_items)[i]);
            }
        }
    } else {
        for i in 0..4 {
            if has(28 + i) {
                e.draw(320 - 32 + i as c_int * 8, -16, (*e.sigil)[i]);
            }
        }
    }
}

/// Sbar_DrawFrags: the four best players above the status bar
///
/// # Safety
/// As `xrs_sbar_drawnum`.
#[no_mangle]
pub unsafe extern "C" fn xrs_sbar_frags() {
    let e = env();
    scores::xrs_sbar_sortfrags();
    let lines = (*e.scoreboardlines).min(4) as usize;
    let mut x = 23 * 8;
    for &k in &(&(*e.fragsort))[..lines] {
        let s = &e.scores()[k as usize];
        let (left, top) = ((*e.x + x + 10) as f32, *e.y);
        e.colors(s.colors, left, [(top - 23) as f32, (top + 4 - 23) as f32], 28.0, [4.0, 3.0]);
        let num = Number::new(s.frags, 3, false);
        if k == (*e.cl).viewentity - 1 {
            // brackets around our own
            e.character(x + 2, -24, 16);
            e.character(x + 32 - 4, -24, 17);
        }
        for (i, &c) in num.bytes()[..3].iter().enumerate() {
            e.character(x + 8 + i as c_int * 8, -24, c);
        }
        x += 32;
    }
}

/// Sbar_DrawFace
///
/// # Safety
/// As `xrs_sbar_drawnum`. `bar_top` is where the status bar starts (vid_conheight - SBAR_HEIGHT).
#[no_mangle]
pub unsafe extern "C" fn xrs_sbar_face(bar_top: c_int) {
    let e = env();
    let cl = &*e.cl;
    if *e.gamemode == GAME_ROGUE && cl.islocalgame == 0 && *e.teamplay > 3 && *e.teamplay < 7 {
        // capture the flag: team colors and frags instead of the face
        let Some(s) = e.scores().get((cl.viewentity as usize).wrapping_sub(1)) else { return };
        e.draw(112, 0, *e.rogue_teambord);
        e.colors(s.colors, (*e.x + 113) as f32, [(bar_top + 3) as f32, (bar_top + 12) as f32], 22.0, [9.0, 9.0]);
        let num = Number::new(s.frags, 3, false);
        for (i, &c) in num.bytes()[..3].iter().enumerate() {
            let x = 109 + 7 * i as c_int;
            if s.colors & 0xf0 != 0 {
                e.character(x, 3, c);
            } else if c != b' ' {
                e.character(x, 3, 18 + c - b'0');
            }
        }
        return;
    }
    let items = e.stat(STAT_ITEMS);
    let [invisible, quad, invulnerable, both] = e.face_powerup;
    let pic = if items & (IT_INVISIBILITY | IT_INVULNERABILITY) == IT_INVISIBILITY | IT_INVULNERABILITY {
        *both
    } else if items & IT_QUAD != 0 {
        *quad
    } else if items & IT_INVISIBILITY != 0 {
        *invisible
    } else if items & IT_INVULNERABILITY != 0 {
        *invulnerable
    } else {
        let health = (e.stat(STAT_HEALTH) / 20).clamp(0, 4);
        (*e.faces)[health as usize][usize::from(cl.time <= cl.faceanimtime as f64)]
    };
    e.draw(112, 0, pic);
}

/// Sbar_SoloScoreboard: monsters, secrets, level name and time
///
/// # Safety
/// As `xrs_sbar_drawnum`.
#[no_mangle]
pub unsafe extern "C" fn xrs_sbar_solo() {
    let e = env();
    let cl = &*e.cl;
    let t = if cl.intermission != 0 { cl.completed_time } else { cl.time };
    let minutes = c_int_f64(t / 60.0);
    let seconds = c_int_f64(t - 60.0 * (t / 60.0).floor());
    let mut line: [c_char; 80] = [0; 80];

    for (x, found, total, with_total, alone) in [
        (8, STAT_MONSTERS, STAT_TOTALMONSTERS, c"Monsters:%3i /%3i", c"Monsters:%3i"),
        (8 + 22 * 8, STAT_SECRETS, STAT_TOTALSECRETS, c"Secrets:%3i /%3i", c"Secrets:%3i"),
    ] {
        let (found, total) = (e.stat(found), e.stat(total));
        if total != 0 {
            (e.snprintf)(line.as_mut_ptr(), line.len(), with_total.as_ptr(), found, total);
        } else if found != 0 {
            (e.snprintf)(line.as_mut_ptr(), line.len(), alone.as_ptr(), found);
        } else {
            continue;
        }
        e.text(x, 4, line.as_ptr());
    }

    // like this: e1m1:The Sligpate Complex, up to a line end
    (e.snprintf)(line.as_mut_ptr(), line.len(), c"%s:%.39s".as_ptr(), cl.worldbasename.as_ptr(), cl.worldmessage.as_ptr());
    let len = line.iter().position(|&c| c == 0 || c == b'\n' as c_char).unwrap_or(line.len() - 1);
    // and cut to leave room for the time, 38 characters in all
    let mut time: [c_char; 40] = [0; 40];
    let timelen = (e.snprintf)(time.as_mut_ptr(), time.len(), c" %i:%02i".as_ptr(), minutes, seconds);
    let max = 38 - timelen.clamp(0, 38);
    line[len.min(max as usize)] = 0;
    e.text(8, 12, line.as_ptr());
    e.text(8 + max * 8, 12, time.as_ptr());
}

/// Sbar_DrawGauge: a picture in up to four horizontal bands: the background color above, `c1` and `c2` (fractions of the
/// range) in their colors, the background color below
///
/// # Safety
/// As `xrs_sbar_drawnum`, `pic` valid. `colors` are those of c1, c2 and the background.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_sbar_gauge(x: f32, y: f32, pic: *mut Pic, width: f32, height: f32, rangey: f32, rangeheight: f32, c1: f32, c2: f32, colors: &[[f32; 4]; 3], drawflags: c_int) {
    fn bound(v: f32, max: f32) -> f32 {
        if v >= 0.0 {
            if v < max { v } else { max }
        } else {
            0.0
        }
    }
    let c2 = bound(c2, 1.0);
    let c1 = bound(c1, 1.0 - c2);
    let edges = [0.0, rangey + rangeheight * (c2 + c1), rangey + rangeheight * c2, rangey, height];
    for (i, color) in [2, 0, 1, 2].into_iter().enumerate() {
        let (top, bottom) = (edges[i], edges[i + 1]);
        if bottom > top {
            let [r, g, b, a] = colors[color];
            let (t0, t1) = (top / height, bottom / height);
            (env().superpic)(x, y + top, pic, width, bottom - top, 0.0, t0, r, g, b, a, 1.0, t0, r, g, b, a, 0.0, t1, r, g, b, a, 1.0, t1, r, g, b, a, drawflags);
        }
    }
}

/// sorts teams: the four real ones first, in this order
unsafe extern "C" fn team_color_compare(a: *const c_void, b: *const c_void) -> c_int {
    // indexed by color: red 4, blue 13, yellow 12, pink 9
    const ORDER: [c_int; 16] = [1001, 1002, 1003, 1004, 1, 1005, 1006, 1007, 1008, 4, 1009, 1010, 3, 2, 1011, 1012];
    let order = |p: *const c_void| ORDER[((**(p as *const *const scoreboard_t)).colors & 15) as usize];
    order(a) - order(b)
}

const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
const YELLOW: [f32; 3] = [1.0, 1.0, 0.0];
const RED: [f32; 3] = [1.0, 0.0, 0.0];

/// Sbar_Score: rank, distance to the leader, score and clock, left of the status bar
///
/// # Safety
/// As `xrs_sbar_drawnum`.
#[no_mangle]
pub unsafe extern "C" fn xrs_sbar_score(margin: c_int) {
    let e = env();
    let cl = &*e.cl;
    let saved = (*e.x, *e.y);
    *e.y = c_int_f32((*e.conheight).value - 44.0);
    *e.x -= margin;
    let num = |x: c_int, y: c_int, num: c_int, digits: c_int, size: c_int, [r, g, b]: [f32; 3]| xrs_sbar_drawxnum(x, y, num, digits, size, r, g, b, 1.0, 0);

    let players = e.scores();
    let me = cl.playerentity - 1;
    if (*e.scorerank).integer != 0 && me >= 0 && (me as usize) < players.len() {
        let me = me as usize;
        if is_team_match() {
            // the other teams in a row, ours big below
            scores::xrs_sbar_sortfrags();
            // the C has room for 16 here, but players of one team with different pants make several entries
            let teams = &(&(*e.teams))[..*e.teamlines as usize];
            let mut order: [*const scoreboard_t; MAX_SCOREBOARD] = [core::ptr::null(); MAX_SCOREBOARD];
            for (o, t) in order.iter_mut().zip(teams) {
                *o = t;
            }
            qsort(order.as_mut_ptr() as *mut c_void, teams.len(), core::mem::size_of::<*const scoreboard_t>(), team_color_compare);
            let mut place = (teams.len() as c_int - 1) * (-12 * 4);
            for &team in &order[..teams.len()] {
                let color = (*team).colors & 15;
                let c = (*e.shirt)[color as usize];
                let brightest = c[0].max(c[1]).max(c[2]) as f32;
                let rgb = c.map(|c| c as f32 / brightest);
                if color == players[me].colors & 15 {
                    num(-32 * 4, 0, (*team).frags, 4, 32, rgb);
                } else {
                    num(place, -12, (*team).frags, 4, 12, rgb);
                    place += 4 * 12;
                }
            }
        } else {
            let score = players[me].frags;
            let mut leader: Option<c_int> = None;
            let mut place = 1;
            for (i, s) in players.iter().enumerate() {
                if s.name[0] != 0 && i != me {
                    leader = Some(leader.map_or(s.frags, |l| l.max(s.frags)));
                    if score < s.frags || (score == s.frags && i < me) {
                        place += 1;
                    }
                }
            }
            let distance = leader.map_or(0, |l| score.wrapping_sub(l));
            num(-3 * 12, -12, place, 3, 12, [WHITE, YELLOW, RED][(place - 1).min(2) as usize]);
            if leader.is_none() {
                num(-32 * 4, 0, score, 4, 32, WHITE);
            }
            let color = if distance >= 0 {
                WHITE
            } else if distance >= -5 {
                YELLOW
            } else {
                RED
            };
            num(-7 * 12, -12, distance, 4, 12, color);
            num(-32 * 4, 0, score, 4, 32, color);
        }
    }

    if (*e.gametime).integer != 0 {
        let clock = |minutes: c_int, seconds: c_int, color: [f32; 3]| {
            num(-12 * 6, 32, minutes, 3, 12, color);
            if (e.is_loaded)(*e.colon) {
                (e.pic)((*e.x - 12 * 3) as f32, (*e.y + 32) as f32, *e.colon, 12.0, 12.0, color[0], color[1], color[2], (*e.alpha_fg).value, 0);
            }
            num(-12 * 2, 32, seconds, -2, 12, color);
        };
        let split = |time: f64| {
            let minutes = c_int_f64((time / 60.0).floor());
            (minutes, c_int_f64(time.floor() - minutes.wrapping_mul(60) as f64))
        };
        let timelimit = *cl.statsf.add(STAT_TIMELIMIT);
        if timelimit != 0.0 {
            let left = (timelimit * 60.0) as f64 - cl.time;
            let left = if 0.0 > left { 0.0 } else { left };
            let (minutes, seconds) = split(left);
            if minutes >= 5 {
                clock(minutes, seconds, WHITE);
            } else if minutes >= 1 {
                clock(minutes, seconds, YELLOW);
            } else {
                // the last minute blinks
                num(-12 * 2, 32, seconds, -2, 12, if c_int_f64(left * 4.0) & 1 != 0 { WHITE } else { RED });
            }
        } else {
            let (minutes, seconds) = split(cl.time);
            clock(minutes, seconds, WHITE);
        }
    }
    (*e.x, *e.y) = saved;
}

