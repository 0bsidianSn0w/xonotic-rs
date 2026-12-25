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

//! From the fields of an entity to the state that is sent, its box for culling, and the map clusters that box is in.

use super::edict::{model_by_index, prog, string, Ed, V3};
use super::engine::*;
use super::num::*;
use super::types::{MAX_EDICTS, MAX_MODELS};
use super::*;
use crate::sys::{entity_state_t, modtype_e, prvm_edict_t};
use core::ptr::null_mut;

const PFLAGS_FULLDYNAMIC: u32 = 128;

/// A copy of an entity's box and map clusters, one for each of sv.sendentities: every client needs them, and in the
/// entity's private data they are far apart. The box and the first 9 clusters are in one cache line.
#[derive(Clone, Copy)]
#[repr(C, align(64))]
pub(super) struct Cull {
    pub mins: V3,
    pub maxs: V3,
    pub numclusters: c_int,
    pub clusters: [c_int; MAX_ENTITYCLUSTERS as usize],
}

static mut CULL: [Cull; MAX_EDICTS] = [Cull { mins: [0.0; 3], maxs: [0.0; 3], numclusters: 0, clusters: [0; 16] }; MAX_EDICTS];

impl Cull {
    #[inline(always)]
    unsafe fn read(ent: Ed) -> Cull {
        let p = ent.private();
        Cull { mins: (*p).cullmins, maxs: (*p).cullmaxs, numclusters: (*p).pvs_numclusters, clusters: (*p).pvs_clusterlist }
    }
    /// after prepare_entity, for the state's place in sv.sendentities
    #[inline(always)]
    pub(super) unsafe fn remember(index: usize, ent: Ed) {
        let p = ent.private();
        let cull = &mut *(&raw mut CULL).cast::<Cull>().add(index);
        cull.mins = (*p).cullmins;
        cull.maxs = (*p).cullmaxs;
        cull.numclusters = (*p).pvs_numclusters;
        // mostly one or two
        let mut i = 0;
        while i < cull.numclusters && i < MAX_ENTITYCLUSTERS {
            cull.clusters[i as usize] = (*p).pvs_clusterlist[i as usize];
            i += 1;
        }
    }
    /// that of a state of sv.sendentities; good until the next call of `remember` or `of`
    #[inline(always)]
    pub(super) unsafe fn of(index: usize, number: c_int) -> *const Cull {
        if index < sv.numsendentities as usize {
            return &raw const CULL[index];
        }
        // a state left from an older frame, when there were more entities
        static mut OLD: Cull = Cull { mins: [0.0; 3], maxs: [0.0; 3], numclusters: 0, clusters: [0; 16] };
        OLD = Cull::read(Ed::of(number));
        &raw const OLD
    }
}

/// A colour field as 1/32nds, unless it is 0 0 0
#[inline(always)]
fn colormod(color: V3) -> Option<[u8; 3]> {
    (dot(&color, &color) != 0.0).then(|| color.map(|c| byte(int(c * 32.0))))
}

/// a light field: 0 to 65535, 0 if it is NaN
#[inline(always)]
fn light(f: f32) -> u32 {
    boundf(0.0, f, 65535.0) as u32
}

/// The radius around an entity that glows or shines in which clients need it although they don't see it.
#[inline(always)]
fn special_radius(lightpflags: u32, light: u32, glowsize: u32, trail: bool, effects: u32) -> u32 {
    let mut radius = 0;
    if lightpflags & PFLAGS_FULLDYNAMIC != 0 {
        radius = light;
    }
    radius = radius.max(glowsize * 4);
    if trail {
        radius = radius.max(100);
    }
    const RADIUS: [(u32, u32); 8] = [
        (EF_BRIGHTFIELD, 80),
        (EF_MUZZLEFLASH, 100),
        (EF_BRIGHTLIGHT, 400),
        (EF_DIMLIGHT, 200),
        (EF_RED, 200),
        (EF_BLUE, 200),
        (EF_FLAME, 250),
        (EF_STARDUST, 100),
    ];
    if effects & (EF_BRIGHTFIELD | EF_MUZZLEFLASH | EF_BRIGHTLIGHT | EF_DIMLIGHT | EF_RED | EF_BLUE | EF_FLAME | EF_STARDUST) != 0 {
        for (effect, r) in RADIUS {
            if effects & effect != 0 {
                radius = radius.max(r);
            }
        }
    }
    radius
}

/// (mut only because it has pointers; nothing writes to it)
static mut DEFAULT: entity_state_t = crate::clents::DEFAULT;

/// Copies a state in two parts, which are small enough for the compiler to do it without calling memcpy
#[inline(always)]
unsafe fn copy_state(to: *mut entity_state_t, from: *const entity_state_t) {
    const WORDS: usize = core::mem::size_of::<entity_state_t>() / 8;
    const FIRST: usize = 14;
    let (to, from) = (to.cast::<u64>(), from.cast::<u64>());
    *to.cast::<[u64; FIRST]>() = *from.cast();
    *to.add(FIRST).cast::<[u64; WORDS - FIRST]>() = *from.add(FIRST).cast();
}

/// SV_PrepareEntityForSending: false if no client needs the entity. `number` is the entity's, and below MAX_EDICTS.
pub(super) unsafe fn prepare_entity(ent: Ed, cs: *mut entity_state_t, number: c_int) -> bool {
    let sendentity = *ent.SendEntity();
    if sendentity == 0 && number > svs.maxclients && sv_onlycsqcnetworking.integer != 0 {
        return false;
    }

    // so far away only if it is NaN
    let origin = *ent.origin();
    if !((dot(&origin, &origin) as f64) < 2000000000.0 * 2000000000.0) {
        return false;
    }

    // EF_NODRAW entities go on: their own client gets them
    let mut effects = uint(*ent.effects());

    let i = int(*ent.modelindex());
    let modelname = *ent.model();
    let modelindex = if i >= 1 && i < MAX_MODELS as c_int && modelname != 0 && *string(modelname) != 0 && !sv.models[i as usize].is_null() { i } else { 0 };

    let mut flags = 0;
    let glowsize = byte(int(*ent.glow_size() * 0.25)) as u32;
    if *ent.glow_trail() != 0.0 {
        flags |= RENDER_GLOWTRAIL;
    }
    if *ent.viewmodelforclient() != 0 {
        flags |= RENDER_VIEWMODEL;
    }

    let color = *ent.color();
    let mut lights = [light(color[0] * 256.0), light(color[1] * 256.0), light(color[2] * 256.0), light(*ent.light_lev())];
    let lightstyle = int(*ent.style()) as u8;
    let mut lightpflags = int(*ent.pflags()) as u8 as u32;
    if gamemode == GAME_TENEBRAE {
        // its EF_FULLDYNAMIC is EF_NODRAW here, its EF_GREEN is EF_ADDITIVE
        if effects & 16 != 0 {
            effects &= !16;
            lightpflags |= PFLAGS_FULLDYNAMIC;
        }
        if effects & 32 != 0 {
            effects &= !32;
            lights = [51, 256, 51, 200];
            lightpflags |= PFLAGS_FULLDYNAMIC;
        }
    }
    let radius = special_radius(lightpflags, lights[3], glowsize, flags & RENDER_GLOWTRAIL != 0, effects);

    let customize = *ent.customizeentityforclient();
    if customize == 0 && number > svs.maxclients && modelindex == 0 && radius == 0 {
        return false;
    }

    copy_state(cs, &raw const DEFAULT);
    let cs = &mut *cs;
    let angles = *ent.angles();
    let colormap = *ent.colormap();
    cs.active = ACTIVE_NETWORK;
    cs.number = number as u16;
    cs.origin = origin;
    cs.angles = angles;
    cs.modelindex = modelindex as u16;
    cs.colormap = uint(colormap) as u8;
    cs.skin = uint(*ent.skin()) as u8;
    cs.frame = uint(*ent.frame()) as u16;
    cs.viewmodelforclient = *ent.viewmodelforclient() as u16;
    cs.exteriormodelforclient = *ent.exteriormodeltoclient() as u16;
    cs.nodrawtoclient = *ent.nodrawtoclient() as u16;
    cs.drawonlytoclient = *ent.drawonlytoclient() as u16;
    cs.customizeentityforclient = customize as _;
    cs.tagentity = *ent.tag_entity() as u16;
    cs.tagindex = int(*ent.tag_index()) as u8;
    cs.glowsize = glowsize as u8;
    cs.traileffectnum = int(*ent.traileffectnum()) as u16;
    if let Some(c) = colormod(*ent.colormod()) {
        cs.colormod = c;
    }
    if let Some(c) = colormod(*ent.glowmod()) {
        cs.glowmod = c;
    }

    cs.alpha = 255;
    let alpha = *ent.alpha() * 255.0;
    if alpha != 0.0 {
        cs.alpha = byte(int(alpha));
    }
    // Half-Life's
    let renderamt = *ent.renderamt();
    if renderamt != 0.0 {
        cs.alpha = byte(int(renderamt));
    }
    cs.scale = 16;
    let scale16 = *ent.scale() * 16.0;
    if scale16 != 0.0 {
        cs.scale = byte(int(scale16));
    }
    cs.glowcolor = 254;
    let glowcolor = *ent.glow_color();
    if glowcolor != 0.0 {
        cs.glowcolor = int(glowcolor) as u8;
    }

    let mut alleffects = effects;
    if *ent.fullbright() != 0.0 {
        alleffects |= EF_FULLBRIGHT;
    }
    let modelflags = *ent.modelflags();
    if modelflags != 0.0 {
        alleffects |= (uint(modelflags) & 0xff) << 24;
    }

    if *ent.movetype() == MOVETYPE_STEP || int(*ent.flags()) & FL_MONSTER != 0 {
        flags |= RENDER_STEP;
    }
    if alleffects & EF_LOWPRECISION != 0 && number != sv.writeentitiestoclient_cliententitynumber && origin.iter().all(|&o| (-32768.0..=32767.0).contains(&o)) {
        flags |= RENDER_LOWPRECISION;
    }
    if colormap >= 1024.0 {
        flags |= RENDER_COLORMAPPED;
    }
    if cs.viewmodelforclient != 0 {
        flags |= RENDER_VIEWMODEL;
    }
    if *ent.sendcomplexanimation() != 0.0 {
        flags |= RENDER_COMPLEXANIMATION;
        animation(ent, cs);
    }
    cs.effects = alleffects as c_int;
    cs.flags = flags;

    cs.light = lights.map(|l| l as u16);
    cs.lightstyle = lightstyle;
    cs.lightpflags = lightpflags as u8;
    cs.specialvisibilityradius = radius as u16;

    // the box it is visible in. The physics box is often smaller than the model.
    let model = model_by_index(modelindex);
    let (mut mins, mut maxs);
    if !model.is_null() && (*model).type_ != modtype_e::mod_null {
        let m = &*model;
        let (lo, hi) = if angles[0] != 0.0 || angles[2] != 0.0 {
            (&m.rotatedmins, &m.rotatedmaxs)
        } else if angles[1] != 0.0 || (effects | m.effects) & EF_ROTATE != 0 {
            (&m.yawmins, &m.yawmaxs)
        } else {
            (&m.normalmins, &m.normalmaxs)
        };
        let scale = cs.scale as f32 * (1.0 / 16.0);
        (mins, maxs) = (ma(&origin, scale, lo), ma(&origin, scale, hi));
    } else {
        (mins, maxs) = (add(&origin, &*ent.mins()), add(&origin, &*ent.maxs()));
    }
    if radius != 0 {
        let r = radius as f32;
        for i in 0..3 {
            mins[i] = minf(mins[i], origin[i] - r);
            maxs[i] = maxf(maxs[i], origin[i] + r);
        }
    }
    cs.netcenter = middle(&mins, &maxs);
    update_clusters(ent, mins, maxs);

    if sendentity != 0 {
        shared_flags(ent, number as usize);
        cs.active = ACTIVE_SHARED;
    }
    true
}

/// The whole animation blend, for games that ask for it
unsafe fn animation(ent: Ed, cs: &mut entity_state_t) {
    if *ent.skeletonindex() >= 1.0 {
        cs.skeletonobject = (*ent.private()).skeleton;
    }
    let blend = &mut cs.framegroupblend;
    let frames = [*ent.frame(), *ent.frame2(), *ent.frame3(), *ent.frame4()];
    let starts = [*ent.frame1time(), *ent.frame2time(), *ent.frame3time(), *ent.frame4time()];
    for i in 0..4 {
        blend[i].frame = int(frames[i]);
        blend[i].start = starts[i] as f64;
    }
    let lerp = [*ent.lerpfrac(), *ent.lerpfrac3(), *ent.lerpfrac4()];
    blend[1].lerp = lerp[0];
    blend[2].lerp = lerp[1];
    blend[3].lerp = lerp[2];
    blend[0].lerp = 1.0 - lerp[0] - lerp[1] - lerp[2];
    cs.frame = 0;
}

/// Finds the map clusters the entity's box touches, if the box has changed. -1 clusters: too many to remember, or the
/// map can't tell; they are looked up every time then.
#[inline(always)]
unsafe fn update_clusters(ent: Ed, mins: V3, maxs: V3) {
    let private = ent.private();
    if mins == (*private).cullmins && maxs == (*private).cullmaxs {
        return;
    }
    (*private).cullmins = mins;
    (*private).cullmaxs = maxs;
    (*private).pvs_numclusters = -1;
    let world = sv.worldmodel;
    if !world.is_null() {
        if let Some(find) = (*world).brush.FindBoxClusters {
            let count = find(world, mins.as_ptr(), maxs.as_ptr(), MAX_ENTITYCLUSTERS, (&raw mut (*private).pvs_clusterlist).cast());
            if count <= MAX_ENTITYCLUSTERS {
                (*private).pvs_numclusters = count;
            }
        }
    }
}

/// Moves what has changed on an entity with CSQC networking (SendFlags) to the flags of every client
unsafe fn shared_flags(ent: Ed, number: usize) {
    let mut sendflags = uint(*ent.SendFlags());
    *ent.SendFlags() = 0.0;
    // the older way: a version number
    let version = uint(*ent.Version());
    if version != 0 {
        if sv.csqcentityversion[number] as u32 != version {
            sendflags = 0xFFFFFF;
        }
        sv.csqcentityversion[number] = version as u8;
    }
    if sendflags != 0 {
        for i in 0..svs.maxclients.max(0) as usize {
            (*svs.clients.add(i)).csqcentitysendflags[number] |= sendflags;
        }
    }
}

/// SV_PrepareEntitiesForSending: the states of all entities that may be sent to someone
pub(super) unsafe fn prepare_entities() {
    let index = (&raw mut sv.sendentitiesindex).cast::<*mut entity_state_t>();
    let states = (&raw mut sv.sendentities).cast::<entity_state_t>();
    *index = null_mut();
    index.write_bytes(0, (*prog()).num_edicts.max(0) as usize);
    let mut count = 0;
    let mut ent = Ed::world().0 as *mut prvm_edict_t;
    let mut e = 1;
    while e < (*prog()).num_edicts {
        ent = ent.add(1);
        let state = states.add(count);
        if !(*ent).free && prepare_entity(Ed(ent), state, e) {
            Cull::remember(count, Ed(ent));
            *index.add(e as usize) = state;
            count += 1;
        }
        e += 1;
    }
    sv.numsendentities = count as c_int;
}
