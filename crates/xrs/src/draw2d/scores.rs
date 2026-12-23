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
//! The order of the players on the scoreboard, and the scoreboards themselves.
//!
//! QuakeC asks for a player by rank with every property it reads, and each time the list is sorted again. The C does
//! that with a bubble sort over the players' records, 1.5 KB apart; here the records are read once and small keys are
//! sorted. A complete bubble sort that only swaps what is strictly out of order is stable, so the keys end in the old
//! position and any sort gives the same order.

use super::hud::{env, MAX_SCOREBOARD};
use crate::msg::write::c_int_f64;
use crate::sys::scoreboard_t;
use crate::v4::c_int as c_int_f32;
use core::ffi::{c_char, c_int};
use core::mem::MaybeUninit;
use core::ptr::null_mut;

const PROTOCOL_QUAKEWORLD: c_int = 12;
const GAME_NEXUIZ: c_int = 5;
const GAME_TRANSFUSION: c_int = 7;
const GAME_VORETOURNAMENT: c_int = 32;

/// IS_OLDNEXUIZ_DERIVED(gamemode)
unsafe fn is_old_nexuiz() -> bool {
    matches!(*env().gamemode, GAME_NEXUIZ | GAME_VORETOURNAMENT)
}

/// Sbar_IsTeammatch: only old Nexuiz uses the team scoreboard
pub unsafe fn is_team_match() -> bool {
    is_old_nexuiz() && *env().teamplay > 0
}

/// Sorts `list` by `value`, highest first, equal ones in their old order. At most 255 entries.
#[inline]
fn sort_descending(list: &mut [c_int], value: impl Fn(c_int) -> c_int) {
    // value (reversed), old position, entry. Not zeroed: that takes longer than sorting a few players.
    let mut keys = [const { MaybeUninit::<u64>::uninit() }; MAX_SCOREBOARD];
    let short = list.len() <= 32;
    let mut n = 0;
    for &entry in list.iter() {
        let reversed = !(value(entry) as u32 ^ 0x8000_0000);
        let key = (reversed as u64) << 32 | (n as u64) << 16 | entry as u64;
        // few or mostly in order: insertion
        let mut j = n;
        // SAFETY: the keys before n are written
        while short && j > 0 && unsafe { keys[j - 1].assume_init() } > key {
            keys[j] = keys[j - 1];
            j -= 1;
        }
        keys[j].write(key);
        n += 1;
    }
    // SAFETY: n keys are written
    let keys = unsafe { &mut *(&mut keys[..n] as *mut [MaybeUninit<u64>] as *mut [u64]) };
    if !short {
        keys.sort_unstable();
    }
    for (entry, key) in list.iter_mut().zip(keys.iter()) {
        *entry = (key & 0xffff) as c_int;
    }
}

/// Sbar_SortFrags: fills fragsort with the players by frags (in a team match by colors, then frags), and the teams
///
/// # Safety
/// Main thread, with the C's HUD state set up, as everything here.
#[no_mangle]
pub unsafe extern "C" fn xrs_sbar_sortfrags() {
    let e = env();
    let players = e.scores();
    let order = &mut *e.fragsort;
    let mut lines = 0;
    for (i, s) in players.iter().enumerate() {
        if s.name[0] != 0 {
            order[lines] = i as c_int;
            lines += 1;
        }
    }
    *e.scoreboardlines = lines as c_int;
    let order = &mut order[..lines];
    sort_descending(order, |i| players[i as usize].frags);

    *e.teamlines = 0;
    if !is_team_match() {
        return;
    }
    sort_descending(order, |i| players[i as usize].colors);
    let teams = &mut *e.teams;
    let mut count = 0;
    let mut color = -1;
    for &i in order.iter() {
        let s = &players[i as usize];
        // a new team; players of one team with different pants aren't always next to each other
        if color != s.colors & 15 {
            color = s.colors & 15;
            let name = match color {
                4 => c"^1Red Team",
                13 => c"^4Blue Team",
                9 => c"^6Pink Team",
                12 => c"^3Yellow Team",
                _ => c"Total Team Score",
            }
            .to_bytes_with_nul();
            let t = &mut teams[count];
            core::ptr::copy_nonoverlapping(name.as_ptr() as *const c_char, t.name.as_mut_ptr(), name.len());
            t.frags = 0;
            t.colors = color + 16 * color;
            count += 1;
        }
        // -666 are spectators
        if s.frags != -666 {
            let t = &mut teams[count - 1];
            t.frags = t.frags.wrapping_add(s.frags);
        }
    }
    *e.teamlines = count as c_int;
    let teamsort = &mut (&mut (*e.teamsort))[..count];
    for (i, t) in teamsort.iter_mut().enumerate() {
        *t = i as c_int;
    }
    sort_descending(teamsort, |i| teams[i as usize].frags);
}

/// Sbar_PrintScoreboardItem: a line of the scoreboard, 8 high
unsafe fn print_item(s: &scoreboard_t, myself: bool, x: f32, y: f32) {
    let e = env();
    let cl = &*e.cl;
    let time = if cl.intermission != 0 { cl.completed_time } else { cl.time };
    let minutes = c_int_f64((time - s.qw_entertime as f64) / 60.0);
    let quakeworld = *e.protocol == PROTOCOL_QUAKEWORLD;
    let font = e.font_sbar();
    if s.qw_spectator == 0 {
        // colors behind the frags
        let maxwidth = (*font).maxwidth;
        let column: c_int = if quakeworld { 14 * 8 } else { 9 * 8 };
        e.colors(s.colors, x + column as f32 * maxwidth, [y + 1.0, y + 4.0], 40.0 * maxwidth, [3.0, 3.0]);
    }

    let mut line: [c_char; 1024] = [0; 1024];
    let (out, size) = (line.as_mut_ptr(), line.len());
    let print = e.snprintf;
    let mark: c_int = if myself { 13 } else { b' ' as c_int };
    let name = s.name.as_ptr();
    let ping = s.qw_ping.clamp(0, 9999);
    let loss = s.qw_packetloss.clamp(0, 99);
    let known = s.qw_ping != 0 || s.qw_packetloss != 0;
    let team = if cl.qw_teamplay != 0 { s.qw_team.as_ptr() } else { c"".as_ptr() };
    match (quakeworld, s.qw_spectator != 0, known) {
        (true, true, true) => print(out, size, c"%4i %3i %4i spectator  %c%s".as_ptr(), ping, loss, minutes, mark, name),
        (true, true, false) => print(out, size, c"         %4i spectator  %c%s".as_ptr(), minutes, mark, name),
        (true, false, true) => print(out, size, c"%4i %3i %4i %5i %-4s %c%s".as_ptr(), ping, loss, minutes, s.frags, team, mark, name),
        (true, false, false) => print(out, size, c"         %4i %5i %-4s %c%s".as_ptr(), minutes, s.frags, team, mark, name),
        (false, true, true) => print(out, size, c"%4i %3i spect %c%s".as_ptr(), ping, loss, mark, name),
        (false, true, false) => print(out, size, c"         spect %c%s".as_ptr(), mark, name),
        (false, false, true) => print(out, size, c"%4i %3i %5i %c%s".as_ptr(), ping, loss, s.frags, mark, name),
        (false, false, false) => print(out, size, c"         %5i %c%s".as_ptr(), s.frags, mark, name),
    };
    (e.string)(x, y, line.as_ptr(), 0, 8.0, 8.0, 1.0, 1.0, 1.0, (*e.alpha_fg).value, 0, null_mut(), false, font);
}

/// the line of player `i`
unsafe fn print_player(i: c_int, x: c_int, y: c_int) {
    let e = env();
    if let Some(s) = e.scores().get(i as usize) {
        print_item(s, i == (*e.cl).playerentity - 1, x as f32, y as f32);
    }
}

/// the colors of the player we are, if we are one
unsafe fn my_team() -> Option<c_int> {
    let e = env();
    e.scores().get(((*e.cl).playerentity as usize).wrapping_sub(1)).map(|s| s.colors & 15)
}

/// The lines of the teams, best first, from `y` down to the end of the screen; returns the y after them.
unsafe fn print_teams(x: c_int, mut y: c_int) -> c_int {
    let e = env();
    for i in 0..*e.teamlines as usize {
        if y >= (*e.conheight).integer {
            break;
        }
        let team = &(*e.teams)[(*e.teamsort)[i] as usize];
        print_item(team, my_team() == Some(team.colors & 15), x as f32, y as f32);
        y += 8;
    }
    y
}

/// Sbar_DeathmatchOverlay after its request for new ping times: the whole scoreboard
///
/// # Safety
/// As `xrs_sbar_sortfrags`. `ranking_width` is the width of the "ranking" picture.
#[no_mangle]
pub unsafe extern "C" fn xrs_sbar_scoreboard(ranking_width: c_int) {
    let e = env();
    xrs_sbar_sortfrags();
    let (conwidth, conheight) = ((*e.conwidth).integer, (*e.conheight).integer);
    let fg = (*e.alpha_fg).value;
    let quakeworld = *e.protocol == PROTOCOL_QUAKEWORLD;
    let lines = *e.scoreboardlines;

    let ymin = 8;
    let ymax = 40 + 8 + if is_team_match() { *e.teamlines * 8 + 5 } else { 0 } + lines * 8 - 1;
    // characters until the name, and an assumed length of the name (longer ones are rare)
    let characters: c_int = if quakeworld { 26 + 15 } else { 16 + 25 };
    let xmin = c_int_f32(conwidth as f32 - (characters * 8) as f32 * (*e.font_sbar()).maxwidth) / 2;
    let xmax = conwidth.wrapping_sub(xmin);
    if is_old_nexuiz() {
        let (w, h) = (xmax.wrapping_sub(xmin).wrapping_add(1 + 2 * 8), ymax - ymin + 1 + 2 * 8);
        (e.pic)(xmin.wrapping_sub(8) as f32, (ymin - 8) as f32, null_mut(), w as f32, h as f32, 0.0, 0.0, 0.0, (*e.alpha_bg).value, 0);
    }
    (e.pic)(((conwidth - ranking_width) / 2) as f32, 8.0, *e.ranking, 0.0, 0.0, 1.0, 1.0, 1.0, fg, 0);

    let mut y = 40;
    let header = if quakeworld { c"ping pl% time frags team  name" } else { c"ping pl% frags  name" };
    (e.string)(xmin as f32, y as f32, header.as_ptr(), 0, 8.0, 8.0, 1.0, 1.0, 1.0, fg, 0, null_mut(), false, e.font_sbar());
    y += 8;
    if is_team_match() {
        y = print_teams(xmin, y) + 5;
    }
    for i in 0..lines as usize {
        if y >= conheight {
            break;
        }
        print_player((*e.fragsort)[i], xmin, y);
        y += 8;
    }
}

/// Sbar_MiniDeathmatchOverlay: the part of the scoreboard around us, next to the status bar
///
/// # Safety
/// As `xrs_sbar_sortfrags`.
#[no_mangle]
pub unsafe extern "C" fn xrs_sbar_miniscoreboard(mut x: c_int, mut y: c_int) {
    let e = env();
    let cl = &*e.cl;
    let (conwidth, conheight) = ((*e.conwidth).integer, (*e.conheight).integer);
    // 0 turns it off, a negative size is the default
    let size = (*e.miniscoreboard_size).value;
    if size == 0.0 {
        return;
    }
    if size > 0.0 {
        y = c_int_f32(conheight as f32 - size * 8.0);
    }
    xrs_sbar_sortfrags();

    let transfusion = *e.gamemode == GAME_TRANSFUSION;
    let mut numlines = if transfusion { conwidth.wrapping_sub(x).wrapping_add(127) / 128 } else { conheight.wrapping_sub(y).wrapping_add(7) / 8 };
    if x >= conwidth || y >= conheight || numlines < 1 {
        return;
    }

    let lines = *e.scoreboardlines;
    let order = &*e.fragsort;
    let me = order[..lines as usize].iter().position(|&i| i == cl.playerentity - 1).map_or(lines, |i| i as c_int);
    let (mut begin, mut end) = (0, lines);
    let mut teamsep = 0;
    if is_team_match() {
        numlines -= *e.teamlines;
        // only our own team. If we aren't listed, the C takes what is left behind the end of the list for us.
        let color_at = |i: c_int| order.get(i as usize).and_then(|&p| e.scores().get(p as usize)).map(|s| s.colors & 15);
        (begin, end) = (me, me);
        if let Some(team) = color_at(me) {
            while begin > 0 && color_at(begin - 1) == Some(team) {
                begin -= 1;
            }
            while end < lines && color_at(end) == Some(team) {
                end += 1;
            }
        }
        // looks better than two players
        if numlines == 2 {
            teamsep = 8;
            numlines = 1;
        }
    }

    // we should be in the middle
    let first = (me - numlines / 2).min(end - numlines).max(begin);
    if transfusion {
        for i in first..end {
            if x >= conwidth {
                break;
            }
            print_player(order[i as usize], x, y);
            x += 128 + 8;
        }
    } else {
        if end - first < numlines {
            y += 8 * (numlines - (end - first)); // align to the bottom
        }
        y = print_teams(x, y) + teamsep;
        for i in first..end {
            if y >= conheight {
                break;
            }
            print_player(order[i as usize], x, y);
            y += 8;
        }
    }
}
