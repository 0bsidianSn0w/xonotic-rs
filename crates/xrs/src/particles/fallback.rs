// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_particles.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! CL_ParticleEffect_Fallback: the effects of Quake and its relatives as built into the engine, for names that
//! effectinfo.txt doesn't define or while cl_particles_quake is on.

use super::burst::{explosion, mark, smoke, sparks, GOODVSBAD2};
use super::effect::{middle, spawn as effect, Spawn};
use super::env::{on, value, Env, Light};
use super::random::{in_box_zyx, lhrandom, one_of_8, rand};
use super::spawn::*;
use super::*;
use core::ffi::c_char;

/// GAME_PRYDON
const PRYDON: c_int = 16;
const WATER_SLIME: c_int = 2 | 4;

/// effectnameindex_t (cl_particles.c checks the numbers used here)
mod id {
    pub const GUNSHOT: i32 = 1;
    pub const GUNSHOTQUAD: i32 = 2;
    pub const SPIKE: i32 = 3;
    pub const SPIKEQUAD: i32 = 4;
    pub const SUPERSPIKE: i32 = 5;
    pub const SUPERSPIKEQUAD: i32 = 6;
    pub const WIZSPIKE: i32 = 7;
    pub const KNIGHTSPIKE: i32 = 8;
    pub const EXPLOSION: i32 = 9;
    pub const EXPLOSIONQUAD: i32 = 10;
    pub const TAREXPLOSION: i32 = 11;
    pub const TELEPORT: i32 = 12;
    pub const LAVASPLASH: i32 = 13;
    pub const SMALLFLASH: i32 = 14;
    pub const FLAMEJET: i32 = 15;
    pub const FLAME: i32 = 16;
    pub const BLOOD: i32 = 17;
    pub const SPARK: i32 = 18;
    pub const PLASMABURN: i32 = 19;
    pub const TEI_G3: i32 = 20;
    pub const TEI_SMOKE: i32 = 21;
    pub const TEI_BIGEXPLOSION: i32 = 22;
    pub const TEI_PLASMAHIT: i32 = 23;
    pub const STARDUST: i32 = 24;
    pub const TR_ROCKET: i32 = 25;
    pub const TR_GRENADE: i32 = 26;
    pub const TR_BLOOD: i32 = 27;
    pub const TR_WIZSPIKE: i32 = 28;
    pub const TR_SLIGHTBLOOD: i32 = 29;
    pub const TR_KNIGHTSPIKE: i32 = 30;
    pub const TR_VORESPIKE: i32 = 31;
    pub const TR_NEHAHRASMOKE: i32 = 32;
    pub const TR_NEXUIZPLASMA: i32 = 33;
    pub const TR_GLOWTRAIL: i32 = 34;
    pub const SVC_PARTICLE: i32 = 35;
}

/// a light that fades by `decay` a second, over at the latest after `lifetime`; `scales`: corona size, ambient,
/// diffuse, specular
unsafe fn flash(e: &Env, org: &[f32; 3], radius: f32, color: [f32; 3], decay: f32, lifetime: f32, scales: [f32; 4]) {
    let [coronasize, ambient, diffuse, specular] = scales;
    (e.lightflash)(&Light { org: *org, radius, color, decay, lifetime, corona: 1.0, coronasize, ambient, diffuse, specular, cubemapnum: 0, nearest: false, shadow: true });
}
/// the scales of a light that lights without shading, and of one that does both
const FLAT: [f32; 4] = [0.25, 1.0, 0.0, 0.0];
const SHADED: [f32; 4] = [0.25, 0.25, 1.0, 1.0];

/// passes the effect on to another one, without what only the first one has (tint, fade, entity)
unsafe fn instead(e: &Env, s: &Spawn, other: c_int, count: f32, palettecolor: c_int) {
    effect(e, &Spawn { effect: other, count, palettecolor, tint: core::ptr::null(), trail_time: core::ptr::null_mut(), fade: 1.0, ..*s });
}

/// how the bullet effects differ
struct Bullet {
    /// count in Quake style, and whether that needs cl_particles_smoke
    quake: f32,
    quake_smoke: bool,
    smoke: f32,
    sparks: f32,
    /// quad damage
    flash: bool,
}

unsafe fn bullet(e: &Env, s: &Spawn, center: &[f32; 3], b: Bullet) {
    if on(e.bulletimpacts) {
        if on(e.quake) {
            if !b.quake_smoke || on(e.smoke) {
                instead(e, s, id::SVC_PARTICLE, b.quake * s.count, 0);
            }
        } else {
            smoke(e, &s.org, &s.vel, b.smoke * s.count);
            sparks(e, &s.org, &s.vel, b.sparks * s.count);
            let org = in_box_zyx(&s.org[0], &s.org[1]);
            new_plain(e, &New { sortorigin: *center, org, kind: PT_STATIC, color: [0x808080; 2], size: 3.0, alpha: 256.0, alphafade: 512.0, blend: ADD, ..PLAIN });
        }
    }
    // bullet hole
    mark(e, center, 16.0, 6.0, 3.0);
    if b.flash {
        flash(e, center, 100.0, [0.15, 0.15, 1.5], 500.0, 0.2, FLAT);
    }
}

/// EFFECT_SVC_PARTICLE: Quake's particle() with a color of the palette
unsafe fn svc_particle(e: &Env, s: &Spawn, center: &[f32; 3]) {
    if !on(e.particles_on) {
        return;
    }
    // bloodhack: this effect in the colors of regular or lightning blood is a blood effect
    if s.count == 1024.0 {
        instead(e, s, id::EXPLOSION, 1.0, 0);
    } else if on(e.bloodhack) && !on(e.quake) && (s.palettecolor == 73 || s.palettecolor == 225) {
        instead(e, s, id::BLOOD, s.count / 2.0, 0);
    } else {
        let base = New { sortorigin: *center, gravity: 0.15, originjitter: 8.0, velocityjitter: 3.0, ..quake(e) };
        let mut count = s.count * value(e.quality);
        while count > 0.0 {
            let color = [e.color((s.palettecolor & !7).wrapping_add(rand() & 7)); 2];
            let lifetime = lhrandom(0.1, 0.4 - 0.1) as f32;
            let (org, vel) = from_boxes(&s.org, &s.vel);
            new_plain(e, &New { org, vel, color, lifetime, ..base });
            count -= 1.0;
        }
    }
}

unsafe fn blood(e: &Env, s: &Spawn, center: &[f32; 3]) {
    static mut ACCUMULATOR: f64 = 0.0;
    if !on(e.blood) {
        return;
    }
    if on(e.quake) {
        instead(e, s, id::SVC_PARTICLE, 2.0 * s.count, 73);
        return;
    }
    let mut stain = (*e.immediatebloodstain).integer >= 1;
    let base = blood_particle(e, center, 1.0);
    let mut left = ACCUMULATOR + s.count as f64 * 0.333 * value(e.quality) as f64;
    while left > 0.0 {
        let (org, vel) = from_boxes(&s.org, &s.vel);
        let part = new_plain(e, &New { org, vel, tex: one_of_8(TEX_BLOODPARTICLE), ..base });
        if stain && !part.is_null() {
            stain = false;
            immediate_blood_stain(e, &*part);
        }
        left -= 1.0;
    }
    ACCUMULATOR = left;
}

/// blood that is thicker the fewer particles (1 / `qd`) there are
unsafe fn blood_particle(e: &Env, center: &[f32; 3], qd: f32) -> New {
    let alpha = qd * value(e.blood_alpha);
    New { sortorigin: *center, kind: PT_BLOOD, color: [0xFFFFFF; 2], size: 8.0, alpha: alpha * 768.0, alphafade: alpha * 384.0, gravity: 1.0, bounce: -1.0, airfriction: 1.0, liquidfriction: 4.0, velocityjitter: 64.0, blend: INVMOD, ..PLAIN }
}

unsafe fn tar_explosion(e: &Env, center: &[f32; 3]) {
    let base = New { sortorigin: *center, org: *center, size: 1.5, originjitter: 16.0, ..PLAIN };
    let (a, b) = ([e.color(66), e.color(71)], [e.color(150), e.color(155)]);
    let count = 1024.0 * value(e.quality);
    let mut i = 0;
    while (i as f32) < count {
        // arguments, from the last one
        let lifetime = if rand() & 1 != 0 { 1.4 } else { 1.0 };
        let n = if i & 1 != 0 {
            New { color: a, airfriction: -4.0, liquidfriction: -4.0, velocityjitter: 256.0, lifetime, ..base }
        } else {
            New { color: b, vel: [0.0, 0.0, lhrandom(-256.0, 512.0) as f32], lifetime, ..base }
        };
        new_plain(e, &n);
        i += 1;
    }
}

unsafe fn lava_splash(e: &Env, center: &[f32; 3]) {
    let base = New { sortorigin: *center, color: [e.color(224), e.color(231)], size: 1.5, gravity: 0.05, ..PLAIN };
    let inc = 8.0 / value(e.quality);
    let mut i = -128.0f32;
    while i < 128.0 {
        let mut j = -128.0f32;
        while j < 128.0 {
            let x = (j as f64 + lhrandom(0.0, inc as f64)) as f32;
            let y = (i as f64 + lhrandom(0.0, inc as f64)) as f32;
            let dir = [x, y, 256.0];
            let org = [center[0] + x, center[1] + y, (center[2] as f64 + lhrandom(0.0, 64.0)) as f32];
            let length = ((x * x + y * y + 256.0 * 256.0) as f64).sqrt();
            let vel = (lhrandom(50.0, 70.0) / length) as f32;
            let lifetime = lhrandom(2.0, 2.62 - 2.0) as f32;
            new_plain(e, &New { org, vel: dir.map(|d| d * vel), lifetime, ..base });
            j += inc;
        }
        i += inc;
    }
}

unsafe fn teleport(e: &Env, center: &[f32; 3]) {
    let quake = on(e.quake);
    let base = New { sortorigin: *center, color: [e.color(7), e.color(14)], size: 1.5, ..PLAIN };
    let inc = if quake { 4.0 } else { 8.0 } / value(e.quality);
    let mut i = -16.0f32;
    while i < 16.0 {
        let mut j = -16.0f32;
        while j < 16.0 {
            let mut k = -24.0f32;
            while k < 32.0 {
                let dir = v4::normalize(v4::V4::new([i * 8.0, j * 8.0, k * 8.0, 0.0])).xyz();
                let vel = lhrandom(50.0, 63.0) as f32;
                // arguments, from the last one
                let lifetime = if quake { lhrandom(0.2, 0.34 - 0.2) as f32 } else { 0.0 };
                let z = ((center[2] + k) as f64 + lhrandom(0.0, inc as f64)) as f32;
                let y = ((center[1] + j) as f64 + lhrandom(0.0, inc as f64)) as f32;
                let x = ((center[0] + i) as f64 + lhrandom(0.0, inc as f64)) as f32;
                let (alpha, alphafade) = if quake { (255.0, 0.0) } else { ((inc as f64 * lhrandom(37.0, 26.0)) as f32, inc * 187.0) };
                new_plain(e, &New { org: [x, y, z], vel: dir.map(|d| d * vel), alpha, alphafade, lifetime, ..base });
                k += inc;
            }
            j += inc;
        }
        i += inc;
    }
    if !quake {
        new_plain(e, &New { sortorigin: *center, org: *center, kind: PT_STATIC, color: [0xffffff; 2], size: 30.0, alpha: 256.0, alphafade: 512.0, qualityreduction: false, blend: ADD, ..PLAIN });
    }
    flash(e, center, 200.0, [2.0; 3], 400.0, 99.0, FLAT);
}

unsafe fn plasma_hit(e: &Env, s: &Spawn, center: &[f32; 3]) {
    mark(e, center, 40.0, 6.0, 8.0);
    let quality = value(e.quality);
    if on(e.smoke) {
        let base = New { sortorigin: *center, kind: PT_SMOKE, color: [0x202020, 0x404040], size: 5.0, alphafade: 512.0, originjitter: 20.0, velocityjitter: 155.0, blend: ADD, ..PLAIN };
        let mut f = 0.0f32;
        while f < s.count {
            let (org, vel) = from_boxes(&s.org, &s.vel);
            new_plain(e, &New { org, vel, tex: one_of_8(TEX_SMOKE), ..base });
            f += 4.0 / quality;
        }
    }
    if on(e.sparks) {
        let base = New { sortorigin: *center, kind: PT_SPARK, color: [0x2030FF, 0x80C0FF], size: 2.0, alphafade: 512.0, velocityjitter: 465.0, blend: ADD, orientation: SPARK, ..PLAIN };
        let mut f = 0.0f32;
        while f < s.count {
            let (org, vel) = from_boxes(&s.org, &s.vel);
            new_plain(e, &New { org, vel, alpha: pick(64.0, 255.0), ..base });
            f += 1.0 / quality;
        }
    }
    flash(e, center, 500.0, [0.6, 1.2, 2.0], 2000.0, 9999.0, SHADED);
}

/// `count` flames or the like, from anywhere in the boxes, of random opacity
unsafe fn cloud(e: &Env, s: &Spawn, mut count: f32, base: &New) {
    while count > 0.0 {
        count -= 1.0;
        let (org, vel) = from_boxes(&s.org, &s.vel);
        new_plain(e, &New { org, vel, alpha: pick(64.0, 128.0), ..*base });
    }
}

/// Trails: a particle every few units along the line.
unsafe fn trail(e: &Env, s: &Spawn, center: &[f32; 3]) {
    let quake_style = on(e.quake);
    if s.dlight {
        let light = match s.effect {
            id::TR_ROCKET => Some(([3.0, 1.5, 0.5], 200.0)),
            id::TR_VORESPIKE if *e.gamemode == PRYDON && !quake_style => Some(([0.3, 0.6, 1.2], 100.0)),
            id::TR_VORESPIKE => Some(([1.2, 0.5, 1.0], 200.0)),
            id::TR_NEXUIZPLASMA => Some(([0.75, 1.5, 3.0], 200.0)),
            _ => None,
        };
        if let Some((color, radius)) = light {
            (e.lightscene)(&Light { org: s.org[1], radius, color, decay: 0.0, lifetime: 0.0, corona: 1.0, coronasize: 0.25, ambient: 0.0, diffuse: 1.0, specular: 1.0, cubemapnum: 0, nearest: false, shadow: true });
        }
    }
    if !s.particles || s.org[0] == s.org[1] {
        return;
    }
    // VectorNormalizeLength
    let mut dir: [f32; 3] = core::array::from_fn(|k| s.org[1][k] - s.org[0][k]);
    let mut len = ((dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]) as f64).sqrt() as f32;
    if len != 0.0 {
        dir = dir.map(|d| d * (1.0 / len));
    }
    let mut dec = 0.0;
    if let Some(left) = s.trail_time.as_mut() {
        dec = -*left;
        *left += len;
        if (*left as f64) < 0.01f32 as f64 {
            return;
        }
        // if we skip out, leave it reset
        *left = 0.0;
    }
    // advance into this frame to reach the first puff location
    let mut pos: [f32; 3] = core::array::from_fn(|k| s.org[0][k] + dec * dir[k]);
    len -= dec;

    let any = on(e.particles_on);
    let smoke = any && on(e.smoke);
    let blood = any && on(e.blood);
    let bubbles = any && on(e.bubbles) && !quake_style && (e.pointcontents)(pos.as_ptr()) & WATER_SLIME != 0;
    let spawns = match s.effect {
        id::TR_BLOOD | id::TR_SLIGHTBLOOD => blood,
        id::TR_ROCKET | id::TR_GRENADE => smoke || bubbles,
        id::TR_WIZSPIKE..=id::TR_GLOWTRAIL => smoke,
        _ => false,
    };
    if !spawns && s.trail_time.is_null() {
        return; // the loop would only count
    }
    let qd = 1.0 / value(e.quality);
    let mut spawned = 0;
    while len >= 0.0 && spawned < 16384 {
        spawned += 1;
        dec = if spawns { puff(e, s, center, &pos, &dir, qd, smoke, bubbles) } else { 3.0 };
        // advance to next time and position
        dec *= qd;
        len -= dec;
        pos = core::array::from_fn(|k| pos[k] + dec * dir[k]);
    }
    if let Some(left) = s.trail_time.as_mut() {
        *left = len;
    }
}

/// the particles at one point of a trail; how far it is to the next at normal quality
#[allow(clippy::too_many_arguments)]
unsafe fn puff(e: &Env, s: &Spawn, center: &[f32; 3], pos: &[f32; 3], dir: &[f32; 3], qd: f32, smoke: bool, bubbles: bool) -> f32 {
    let quake_style = on(e.quake);
    let base = New { sortorigin: *center, org: *pos, ..PLAIN };
    let square = New { sortorigin: *center, org: *pos, ..quake(e) };
    let glow = New { kind: PT_STATIC, blend: ADD, ..base };
    let color = |i: c_int| [e.color(i); 2];
    // Quake's two rows of particles that part to the sides
    let sides = |color: [c_int; 2]| {
        let n = New { color, lifetime: 0.5, ..square };
        new_plain(e, &New { vel: [30.0 * dir[1], 30.0 * -dir[0], 0.0], ..n });
        new_plain(e, &New { vel: [30.0 * -dir[1], 30.0 * dir[0], 0.0], ..n });
    };
    let mut dec = 3.0;
    match s.effect {
        id::TR_BLOOD | id::TR_SLIGHTBLOOD => {
            let slight = s.effect == id::TR_SLIGHTBLOOD;
            if quake_style {
                if slight {
                    dec = 6.0;
                }
                new_plain(e, &New { color: color(67 + (rand() & 3)), gravity: 0.25, originjitter: 3.0, lifetime: 2.0, ..square });
            } else {
                dec = if slight { 32.0 } else { 16.0 };
                let vel = in_box_zyx(&s.vel[0], &s.vel[1]);
                new_plain(e, &New { org: *pos, vel, tex: one_of_8(TEX_BLOODPARTICLE), ..blood_particle(e, center, qd) });
            }
        }
        id::TR_ROCKET if smoke => {
            if quake_style {
                let r = rand() & 3;
                new_plain(e, &New { color: color(RAMP3[r as usize]), gravity: -0.10, originjitter: 3.0, lifetime: (0.1372549 * (6 - r) as f64) as f32, ..square });
            } else {
                let (alpha, fade) = (value(e.smoke_alpha), value(e.smoke_alphafade));
                new_plain(e, &New { kind: PT_SMOKE, color: [0x303030, 0x606060], tex: one_of_8(TEX_SMOKE), size: 3.0, alpha: alpha * 62.0, alphafade: fade * 62.0, ..glow });
                new_plain(e, &New { color: [0x801010, 0xFFA020], tex: one_of_8(TEX_SMOKE), size: 3.0, alpha: alpha * 288.0, alphafade: fade * 1400.0, velocityjitter: 20.0, ..glow });
            }
        }
        id::TR_GRENADE if smoke => {
            if quake_style {
                let r = 2 + rand() % 4;
                new_plain(e, &New { color: color(RAMP3[r as usize]), gravity: -0.15, originjitter: 3.0, lifetime: (0.1372549 * (6 - r) as f64) as f32, ..square });
            } else {
                new_plain(e, &New { kind: PT_SMOKE, color: [0x303030, 0x606060], tex: one_of_8(TEX_SMOKE), size: 3.0, alpha: value(e.smoke_alpha) * 50.0, alphafade: value(e.smoke_alphafade) * 75.0, ..glow });
            }
        }
        id::TR_WIZSPIKE => {
            if quake_style {
                dec = 6.0;
                sides(color(52 + (rand() & 7)));
            } else if *e.gamemode == GOODVSBAD2 {
                dec = 6.0;
                new_plain(e, &New { color: [0x00002E, 0x000030], size: 6.0, alpha: 128.0, alphafade: 384.0, ..glow });
            } else {
                new_plain(e, &New { color: color(20 + (rand() & 7)), size: 2.0, alpha: 64.0, alphafade: 192.0, ..glow });
            }
        }
        id::TR_KNIGHTSPIKE => {
            if quake_style {
                dec = 6.0;
                sides(color(230 + (rand() & 7)));
            } else {
                new_plain(e, &New { color: color(226 + (rand() & 7)), size: 2.0, alpha: 64.0, alphafade: 192.0, ..glow });
            }
        }
        id::TR_VORESPIKE => {
            if quake_style {
                new_plain(e, &New { color: color(152 + (rand() & 3)), originjitter: 8.0, lifetime: 0.3, ..square });
            } else if *e.gamemode == GOODVSBAD2 {
                dec = 6.0;
                let second = e.color(rand() & 255);
                let first = e.color(rand() & 255);
                new_plain(e, &New { color: [first, second], size: 6.0, alphafade: 384.0, ..base });
            } else if *e.gamemode == PRYDON {
                dec = 6.0;
                new_plain(e, &New { color: [0x103040, 0x204050], size: 6.0, alpha: 64.0, alphafade: 192.0, ..glow });
            } else {
                new_plain(e, &New { color: [0x502030; 2], size: 3.0, alpha: 64.0, alphafade: 192.0, ..glow });
            }
        }
        id::TR_NEHAHRASMOKE => {
            dec = 7.0;
            let vel = [0.0, 0.0, lhrandom(4.0, 8.0) as f32];
            new_plain(e, &New { color: [0x303030, 0x606060], tex: one_of_8(TEX_SMOKE), size: 7.0, alpha: 64.0, alphafade: 320.0, vel, velocityjitter: 4.0, qualityreduction: false, ..base });
        }
        id::TR_NEXUIZPLASMA => {
            dec = 4.0;
            new_plain(e, &New { color: [0x283880; 2], size: 4.0, alphafade: 1024.0, velocityjitter: 16.0, ..glow });
        }
        id::TR_GLOWTRAIL => {
            new_plain(e, &New { color: color(s.palettecolor), size: 5.0, alpha: 128.0, alphafade: 320.0, ..base });
        }
        _ => {}
    }
    if bubbles && matches!(s.effect, id::TR_ROCKET | id::TR_GRENADE) {
        let alpha = pick(128.0, 512.0);
        new_plain(e, &New { kind: PT_BUBBLE, color: [0x404040, 0x808080], tex: TEX_BUBBLE, size: 2.0, alpha, alphafade: 512.0, gravity: -0.25, bounce: 1.5, airfriction: 0.0625, liquidfriction: 0.25, velocityjitter: 16.0, blend: ADD, ..base });
    }
    dec
}
const RAMP3: [c_int; 6] = [0x6d, 0x6b, 6, 5, 4, 3];

/// CL_ParticleEffect_Fallback
pub unsafe fn spawn(e: &Env, s: &Spawn) {
    let center = middle(&s.org[0], &s.org[1]);
    let center = &center;
    let quality = value(e.quality);
    let hot = [0x6f0f00, 0xe3974f];
    match s.effect {
        id::SVC_PARTICLE => svc_particle(e, s, center),
        id::WIZSPIKE => instead(e, s, id::SVC_PARTICLE, 30.0 * s.count, 20),
        id::KNIGHTSPIKE => instead(e, s, id::SVC_PARTICLE, 20.0 * s.count, 226),
        id::SPIKE | id::SPIKEQUAD => bullet(e, s, center, Bullet { quake: 10.0, quake_smoke: true, smoke: 4.0, sparks: 15.0, flash: s.effect == id::SPIKEQUAD }),
        id::SUPERSPIKE | id::SUPERSPIKEQUAD => bullet(e, s, center, Bullet { quake: 20.0, quake_smoke: true, smoke: 8.0, sparks: 30.0, flash: s.effect == id::SUPERSPIKEQUAD }),
        id::GUNSHOT | id::GUNSHOTQUAD => bullet(e, s, center, Bullet { quake: 20.0, quake_smoke: false, smoke: 4.0, sparks: 20.0, flash: s.effect == id::GUNSHOTQUAD }),
        id::BLOOD => blood(e, s, center),
        id::SPARK => sparks(e, &s.org, &s.vel, s.count),
        id::PLASMABURN => {
            // plasma scorch mark
            mark(e, center, 40.0, 6.0, 6.0);
            flash(e, center, 200.0, [1.0; 3], 1000.0, 0.2, FLAT);
        }
        id::EXPLOSION => {
            explosion(e, center);
            flash(e, center, 350.0, [4.0, 2.0, 0.5], 700.0, 0.5, SHADED);
        }
        id::EXPLOSIONQUAD => {
            explosion(e, center);
            flash(e, center, 350.0, [2.5, 2.0, 4.0], 700.0, 0.5, SHADED);
        }
        id::TAREXPLOSION => {
            if on(e.quake) {
                tar_explosion(e, center);
            } else {
                explosion(e, center);
            }
            flash(e, center, 600.0, [1.6, 0.8, 2.0], 1200.0, 0.5, SHADED);
        }
        id::SMALLFLASH => flash(e, center, 200.0, [2.0; 3], 1000.0, 0.2, SHADED),
        id::FLAMEJET => cloud(e, s, s.count * quality, &New { sortorigin: *center, kind: PT_SMOKE, color: hot, size: 4.0, alphafade: 384.0, gravity: -1.0, bounce: 1.1, airfriction: 1.0, liquidfriction: 4.0, velocityjitter: 128.0, blend: ADD, ..PLAIN }),
        id::LAVASPLASH => lava_splash(e, center),
        id::TELEPORT => teleport(e, center),
        id::TEI_G3 => {
            new_plain(e, &New { sortorigin: *center, org: s.org[0], vel: s.org[1], kind: PT_BEAM, color: [0xFFFFFF; 2], tex: TEX_BEAM, size: 8.0, alpha: 256.0, alphafade: 256.0, qualityreduction: false, blend: ADD, orientation: HBEAM, ..PLAIN });
        }
        id::TEI_SMOKE => {
            if on(e.smoke) {
                let base = New { sortorigin: *center, kind: PT_SMOKE, color: [0x202020, 0x404040], size: 5.0, alphafade: 512.0, originjitter: 1.5, velocityjitter: 6.0, blend: ADD, ..PLAIN };
                let mut count = s.count * (0.25 * quality);
                while count > 0.0 {
                    count -= 1.0;
                    let (org, vel) = from_boxes(&s.org, &s.vel);
                    new_plain(e, &New { org, vel, tex: one_of_8(TEX_SMOKE), ..base });
                }
            }
        }
        id::TEI_BIGEXPLOSION => {
            explosion(e, center);
            flash(e, center, 500.0, [2.5, 2.0, 1.0], 500.0, 9999.0, [0.25, 0.5, 1.0, 1.0]);
        }
        id::TEI_PLASMAHIT => plasma_hit(e, s, center),
        id::FLAME => {
            let count = if s.particles { s.count } else { 0.0 };
            cloud(e, s, count * (300.0 * quality), &New { sortorigin: *center, kind: PT_SMOKE, color: hot, size: 4.0, alphafade: 384.0, gravity: -1.0, airfriction: 1.0, liquidfriction: 4.0, originjitter: 16.0, velocityjitter: 128.0, blend: ADD, ..PLAIN });
            flash(e, center, 200.0, [2.0, 1.5, 0.5], 0.0, 0.0, SHADED);
        }
        id::STARDUST => {
            let count = if s.particles { s.count } else { 0.0 };
            cloud(e, s, count * (200.0 * quality), &New { sortorigin: *center, kind: PT_STATIC, color: [0x903010, 0xFFD030], size: 4.0, alphafade: 128.0, gravity: 1.0, airfriction: 0.2, liquidfriction: 0.8, originjitter: 16.0, velocityjitter: 128.0, blend: ADD, ..PLAIN });
            flash(e, center, 200.0, [1.0, 0.7, 0.3], 0.0, 0.0, SHADED);
        }
        _ => {
            let name = e.names.add(s.effect as usize) as *const c_char;
            if core::ffi::CStr::from_ptr(name).to_bytes().starts_with(b"TR_") {
                trail(e, s, center);
            } else {
                (e.dprintf)(c"CL_ParticleEffect_Fallback: no fallback found for effect %s\n".as_ptr(), name);
            }
        }
    }
}


