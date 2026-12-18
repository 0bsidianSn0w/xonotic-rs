// Copyright (C) 2002-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk), bones_was_here and Andreas Kirsch (BlackHC)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_collision.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The client's traces through the world, the network entities and the CSQC entities (replaces CL_TracePoint,
//! CL_TraceLine and CL_TraceBox in engine/cl_collision.c). One function does all three, as the C's three copies
//! differ only in their clip calls and the move box; each mode follows its C copy exactly, quirks included (the
//! point trace's monster clip is a zero-length box trace, the line trace's clips monsters as boxes only for
//! missiles, the box trace's point-vs-point test can never pass because points went to the other two).
//!
//! The C may leave these through a longjmp (Host_Error on a bad edict number), so nothing here has a destructor.

use crate::sys::*;
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::os::raw::c_char;

extern "C" {
    fn CL_GetModelFromEdict(ed: *mut prvm_edict_t) -> *mut model_t;
    static vec3_origin: vec3_t;
    fn PRVM_EDICT_NUM_ERROR(prog: *mut prvm_prog_t, n: u32, filename: *const c_char, fileline: i32) -> u32;
}

pub const MODE_POINT: i32 = 0;
pub const MODE_LINE: i32 = 1;
pub const MODE_BOX: i32 = 2;

const SOLID_TRIGGER: f32 = 1.0;
const SOLID_BBOX: f32 = 2.0;
const SOLID_SLIDEBOX: f32 = 3.0;
const SOLID_BSP: f32 = 4.0;
const SOLID_CORPSE: f32 = 5.0;
const MOVE_NOMONSTERS: i32 = 1;
const MOVE_MISSILE: i32 = 2;
const MOVE_WORLDONLY: i32 = 3;
const MOVE_HITMODEL: i32 = 4;
const FL_MONSTER: i32 = 32;
const SUPERCONTENTS_SOLID: i32 = 0x1;
const SUPERCONTENTS_BODY: i32 = 0x20;
const SUPERCONTENTS_CORPSE: i32 = 0x40;
const SUPERCONTENTS_MONSTERCLIP: i32 = 0x200;
const SUPERCONTENTS_PLAYERCLIP: i32 = 0x100;
pub const MAX_EDICTS: usize = 32768;
/// PRVM_PROG_CLIENT
const PROG_CLIENT: usize = 1;

/// C's (int) of a float as the engine's C compiles it on this CPU. x86 (cvttss2si): out of range and NaN give
/// INT_MIN. Elsewhere (arm64 fcvtzs) it saturates and NaN gives 0, which is Rust's `as`.
#[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
#[inline]
pub fn c_int(f: f32) -> i32 {
    f as i32
}
#[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
#[inline]
pub fn c_int(f: f32) -> i32 {
    if f.is_nan() || f >= 2147483648.0 || f < -2147483648.0 {
        i32::MIN
    } else {
        f as i32
    }
}

struct Touched(UnsafeCell<[*mut prvm_edict_t; MAX_EDICTS]>);
thread_local! {
    /// the C's `static prvm_edict_t *touchedicts[MAX_EDICTS]` (per thread here, so it can't be shared by accident)
    static TOUCHED: Touched = const { Touched(UnsafeCell::new([std::ptr::null_mut(); MAX_EDICTS])) };
}

#[inline]
unsafe fn prog() -> *mut prvm_prog_t {
    std::ptr::addr_of_mut!(prvm_prog_list[PROG_CLIENT])
}
#[inline]
unsafe fn fp(_prog: *mut prvm_prog_t, ed: *const prvm_edict_t, ofs: i32) -> *mut f32 {
    (*ed).fields.fp.offset(ofs as isize)
}
#[inline]
unsafe fn ffloat(prog: *mut prvm_prog_t, ed: *const prvm_edict_t, ofs: i32) -> f32 {
    *fp(prog, ed, ofs)
}
#[inline]
unsafe fn fvec(prog: *mut prvm_prog_t, ed: *const prvm_edict_t, ofs: i32) -> [f32; 3] {
    *(fp(prog, ed, ofs) as *const [f32; 3])
}
#[inline]
unsafe fn fedict(prog: *mut prvm_prog_t, ed: *const prvm_edict_t, ofs: i32) -> i32 {
    *(fp(prog, ed, ofs) as *const i32)
}
/// PRVM_PROG_TO_EDICT with its bounds check (the error names the upstream call site)
#[inline]
unsafe fn prog_to_edict(prog: *mut prvm_prog_t, n: i32, line: i32) -> *mut prvm_edict_t {
    let i = if (n as u32) < (*prog).max_edicts as u32 {
        n as u32
    } else {
        PRVM_EDICT_NUM_ERROR(prog, n as u32, c"cl_collision.c".as_ptr() as *const c_char, line)
    };
    (*prog).edicts.add(i as usize)
}

#[inline]
fn eq3(a: &[f32; 3], b: &[f32; 3]) -> bool {
    a[0] == b[0] && a[1] == b[1] && a[2] == b[2]
}
#[inline]
fn overlap(a: &[f32; 3], b: &[f32; 3], c: &[f32; 3], d: &[f32; 3]) -> bool {
    a[0] <= d[0] && b[0] >= c[0] && a[1] <= d[1] && b[1] >= c[1] && a[2] <= d[2] && b[2] >= c[2]
}
#[inline]
fn mind(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}
#[inline]
fn maxd(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}
#[inline]
fn minf(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}
#[inline]
fn maxf(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// `CL_TracePoint` (mode 0: `start`), `CL_TraceLine` (1: `start`, `end`, `hitsurfaces`), `CL_TraceBox` (2: `start`,
/// `mins`, `maxs`, `end`); the C wrappers pass what their mode doesn't use as anything.
///
/// # Safety
/// As the C: the client state, its world and CSQC VM set up as the engine keeps them.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_cl_trace(
    out: *mut trace_t,
    mode: i32,
    start: *const f32,
    mins: *const f32,
    maxs: *const f32,
    end: *const f32,
    type_: i32,
    passedict: *mut prvm_edict_t,
    hit: i32,
    skip: i32,
    skipmat: i32,
    extend: f32,
    hitnetworkbrushmodels: bool,
    hitnetworkplayers: bool,
    hitnetworkentity: *mut i32,
    hitcsqcentities: bool,
    hitsurfaces: bool,
) {
    let s = *(start as *const [f32; 3]);
    if mode == MODE_BOX {
        let (mn, mx, e) = (*(mins as *const [f32; 3]), *(maxs as *const [f32; 3]), *(end as *const [f32; 3]));
        if eq3(&mn, &mx) {
            let ss = [s[0] + mn[0], s[1] + mn[1], s[2] + mn[2]];
            let se = [e[0] + mn[0], e[1] + mn[1], e[2] + mn[2]];
            if eq3(&s, &e) {
                xrs_cl_trace(out, MODE_POINT, ss.as_ptr(), mins, maxs, end, type_, passedict, hit, skip, skipmat, extend, hitnetworkbrushmodels, hitnetworkplayers, hitnetworkentity, hitcsqcentities, false);
            } else {
                xrs_cl_trace(out, MODE_LINE, ss.as_ptr(), mins, maxs, se.as_ptr(), type_, passedict, hit, skip, skipmat, extend, hitnetworkbrushmodels, hitnetworkplayers, hitnetworkentity, hitcsqcentities, false);
            }
            for k in 0..3 {
                (*out).endpos[k] -= mn[k] as f64;
            }
            return;
        }
    } else if mode == MODE_LINE && eq3(&s, &*(end as *const [f32; 3])) {
        xrs_cl_trace(out, MODE_POINT, start, mins, maxs, end, type_, passedict, hit, skip, skipmat, extend, hitnetworkbrushmodels, hitnetworkplayers, hitnetworkentity, hitcsqcentities, false);
        return;
    }
    *out = trace(mode, start, mins, maxs, end, type_, passedict, hit, skip, skipmat, extend, hitnetworkbrushmodels, hitnetworkplayers, hitnetworkentity, hitcsqcentities, hitsurfaces);
}

#[allow(clippy::too_many_arguments)]
unsafe fn trace(
    mode: i32,
    start: *const f32,
    mins: *const f32,
    maxs: *const f32,
    end: *const f32,
    type_: i32,
    mut passedict: *mut prvm_edict_t,
    hit: i32,
    skip: i32,
    skipmat: i32,
    extend: f32,
    hitnetworkbrushmodels: bool,
    hitnetworkplayers: bool,
    hitnetworkentity: *mut i32,
    hitcsqcentities: bool,
    hitsurfaces: bool,
) -> trace_t {
    let prog = prog();
    let c = &mut *std::ptr::addr_of_mut!(cl);
    let fo = &(*prog).fieldoffsets;
    let mut tr: trace_t = std::mem::zeroed();
    let mut ct: trace_t = std::mem::zeroed();
    let origin3 = vec3_origin.as_ptr();

    if !hitnetworkentity.is_null() {
        *hitnetworkentity = 0;
    }
    let clipstart = *(start as *const [f32; 3]);
    let clipend = if mode == MODE_POINT { clipstart } else { *(end as *const [f32; 3]) };
    let (clipmins, clipmaxs) = if mode == MODE_BOX { (*(mins as *const [f32; 3]), *(maxs as *const [f32; 3])) } else { ([0.0; 3], [0.0; 3]) };
    let (mut clipmins2, mut clipmaxs2) = (clipmins, clipmaxs);

    // the world
    match mode {
        MODE_POINT => Collision_ClipPointToWorld(&mut ct, c.worldmodel, clipstart.as_ptr(), hit, skip, skipmat),
        MODE_LINE => Collision_ClipLineToWorld(&mut ct, c.worldmodel, clipstart.as_ptr(), clipend.as_ptr(), hit, skip, skipmat, extend, hitsurfaces),
        _ => Collision_ClipToWorld(&mut ct, c.worldmodel, clipstart.as_ptr(), clipmins.as_ptr(), clipmaxs.as_ptr(), clipend.as_ptr(), hit, skip, skipmat, extend),
    }
    ct.worldstartsolid = ct.startsolid;
    ct.bmodelstartsolid = ct.startsolid;
    if ct.startsolid || ct.fraction < 1.0 {
        ct.ent = (*prog).edicts as *mut c_void;
    }
    if type_ == MOVE_WORLDONLY {
        return ct;
    }
    if type_ == MOVE_MISSILE {
        for i in 0..3 {
            clipmins2[i] -= 15.0;
            clipmaxs2[i] += 15.0;
        }
    }

    // the box around the whole move
    let (mut boxmins, mut boxmaxs) = ([0f32; 3], [0f32; 3]);
    match mode {
        MODE_POINT => {
            for i in 0..3 {
                boxmins[i] = clipstart[i] - 1.0;
                boxmaxs[i] = clipstart[i] + 1.0;
            }
        }
        MODE_LINE => {
            for i in 0..3 {
                boxmins[i] = (mind(clipstart[i] as f64, ct.endpos[i]) + clipmins2[i] as f64 - 1.0) as f32;
                boxmaxs[i] = (maxd(clipstart[i] as f64, ct.endpos[i]) + clipmaxs2[i] as f64 + 1.0) as f32;
            }
        }
        _ => {
            // bmodels are clipped with the hull size if the world is q1bsp or hlbsp
            let (mut hullmins, mut hullmaxs) = (clipmins, clipmaxs);
            if let Some(w) = c.worldmodel.as_mut() {
                if let Some(f) = w.brush.RoundUpToHullSize {
                    f(w, clipmins.as_ptr(), clipmaxs.as_ptr(), hullmins.as_mut_ptr(), hullmaxs.as_mut_ptr());
                }
            }
            for i in 0..3 {
                boxmins[i] = (mind(clipstart[i] as f64, ct.endpos[i]) + minf(hullmins[i], clipmins2[i]) as f64 - 1.0) as f32;
                boxmaxs[i] = (maxd(clipstart[i] as f64, ct.endpos[i]) + maxf(hullmaxs[i], clipmaxs2[i]) as f64 + 1.0) as f32;
            }
        }
    }
    if sv_debugmove.integer != 0 {
        boxmins = [-999999999.0; 3];
        boxmaxs = [999999999.0; 3];
    }

    // the world as passedict is no passedict
    if passedict == (*prog).edicts {
        passedict = std::ptr::null_mut();
    }
    let passedictprog = if passedict.is_null() { 0 } else { passedict.offset_from((*prog).edicts) as i32 };
    let pointtrace = mode != MODE_BOX || eq3(&clipmins, &clipmaxs);
    let line = [282, 506, 757][mode as usize];
    let traceowner = if passedict.is_null() { std::ptr::null_mut() } else { prog_to_edict(prog, fedict(prog, passedict, fo.owner), line) };
    let clipgroup = if passedict.is_null() { 0 } else { c_int(ffloat(prog, passedict, fo.clipgroup)) };

    // network brush models
    if hitnetworkbrushmodels {
        for i in 0..c.num_brushmodel_entities.max(0) as usize {
            let n = *c.brushmodel_entities.add(i);
            let ent = &mut (*c.entities.offset(n as isize)).render;
            if !overlap(&boxmins, &boxmaxs, &ent.mins, &ent.maxs) {
                continue;
            }
            match mode {
                MODE_POINT => Collision_ClipPointToGenericEntity(&mut tr, ent.model, ent.frameblend.as_ptr(), ent.skeleton, origin3, origin3, 0, &mut ent.matrix, &mut ent.inversematrix, start, hit, skip, skipmat),
                MODE_LINE => Collision_ClipLineToGenericEntity(&mut tr, ent.model, ent.frameblend.as_ptr(), ent.skeleton, origin3, origin3, 0, &mut ent.matrix, &mut ent.inversematrix, start, end, hit, skip, skipmat, extend, hitsurfaces),
                _ => Collision_ClipToGenericEntity(&mut tr, ent.model, ent.frameblend.as_ptr(), ent.skeleton, origin3, origin3, 0, &mut ent.matrix, &mut ent.inversematrix, start, mins, maxs, end, hit, skip, skipmat, extend),
            }
            if ct.fraction > tr.fraction && !hitnetworkentity.is_null() {
                *hitnetworkentity = n;
            }
            Collision_CombineTraces(&mut ct, &tr, std::ptr::null_mut(), true);
        }
    }

    // network players
    if hitnetworkplayers {
        let nexuiz = gamemode == gamemode_t::GAME_NEXUIZ || gamemode == gamemode_t::GAME_VORETOURNAMENT;
        let me = c.scores.wrapping_offset(c.playerentity as isize - 1);
        if !(nexuiz && ((*me).frags == -666 || (*me).frags == -616)) {
            for i in 1..=c.maxclients {
                let ent = &mut (*c.entities.offset(i as isize)).render;
                if i == c.playerentity || *c.entities_active.offset(i as isize) == 0 {
                    continue;
                }
                let sc = &*c.scores.offset(i as isize - 1);
                if sc.name[0] == 0 || (nexuiz && (sc.frags == -666 || sc.frags == -616)) {
                    continue;
                }
                let mut o = [0f32; 3];
                Matrix4x4_OriginFromMatrix(&ent.matrix, o.as_mut_ptr());
                let entmins = [o[0] + c.playerstandmins[0], o[1] + c.playerstandmins[1], o[2] + c.playerstandmins[2]];
                let entmaxs = [o[0] + c.playerstandmaxs[0], o[1] + c.playerstandmaxs[1], o[2] + c.playerstandmaxs[2]];
                if !overlap(&boxmins, &boxmaxs, &entmins, &entmaxs) {
                    continue;
                }
                let (mut m, mut im): (matrix4x4_t, matrix4x4_t) = (std::mem::zeroed(), std::mem::zeroed());
                Matrix4x4_CreateTranslate(&mut m, o[0] as f64, o[1] as f64, o[2] as f64);
                Matrix4x4_CreateTranslate(&mut im, -o[0] as f64, -o[1] as f64, -o[2] as f64);
                let (pmn, pmx) = (c.playerstandmins.as_ptr(), c.playerstandmaxs.as_ptr());
                let nul = std::ptr::null_mut();
                match mode {
                    MODE_POINT => Collision_ClipPointToGenericEntity(&mut tr, nul, std::ptr::null(), std::ptr::null(), pmn, pmx, SUPERCONTENTS_BODY, &mut m, &mut im, start, hit, skip, skipmat),
                    MODE_LINE => Collision_ClipLineToGenericEntity(&mut tr, nul, std::ptr::null(), std::ptr::null(), pmn, pmx, SUPERCONTENTS_BODY, &mut m, &mut im, start, end, hit, skip, skipmat, extend, hitsurfaces),
                    _ => Collision_ClipToGenericEntity(&mut tr, nul, std::ptr::null(), std::ptr::null(), pmn, pmx, SUPERCONTENTS_BODY, &mut m, &mut im, start, mins, maxs, end, hit, skip, skipmat, extend),
                }
                if ct.fraction > tr.fraction && !hitnetworkentity.is_null() {
                    *hitnetworkentity = i;
                }
                Collision_CombineTraces(&mut ct, &tr, std::ptr::null_mut(), false);
            }
        }
    }

    // CSQC entities: World_EntitiesInBox only returns ones whose box overlaps the move's
    let list = TOUCHED.with(|t| t.0.get() as *mut *mut prvm_edict_t);
    let mut n = 0i32;
    if hitcsqcentities {
        n = World_EntitiesInBox(&mut c.world, boxmins.as_ptr(), boxmaxs.as_ptr(), MAX_EDICTS as i32, list);
        if n > MAX_EDICTS as i32 {
            Con_Printf(c"CL_EntitiesInBox returned %i edicts, max was %i\n".as_ptr(), n, MAX_EDICTS as i32);
            n = MAX_EDICTS as i32;
        }
    }
    for i in 0..n.max(0) as usize {
        let touch = *list.add(i);
        let solid = ffloat(prog, touch, fo.solid);
        if solid < SOLID_BBOX {
            continue;
        }
        if type_ == MOVE_NOMONSTERS && solid != SOLID_BSP {
            continue;
        }
        let monster = c_int(ffloat(prog, touch, fo.flags)) & FL_MONSTER != 0;
        if !passedict.is_null() {
            if passedict == touch || traceowner == touch || passedictprog == fedict(prog, touch, fo.owner) {
                continue;
            }
            if clipgroup != 0 && clipgroup == c_int(ffloat(prog, touch, fo.clipgroup)) {
                continue;
            }
            // points against points can't collide
            if pointtrace && eq3(&fvec(prog, touch, fo.mins), &fvec(prog, touch, fo.maxs)) && (type_ != MOVE_MISSILE || !monster) {
                continue;
            }
        }
        let bodysupercontents = if solid == SOLID_CORPSE { SUPERCONTENTS_CORPSE } else { SUPERCONTENTS_BODY };
        let mut model: *mut model_t = std::ptr::null_mut();
        if c_int(solid) == SOLID_BSP as i32 || type_ == MOVE_HITMODEL {
            model = CL_GetModelFromEdict(touch);
        }
        let o = fvec(prog, touch, fo.origin);
        let (mut m, mut im): (matrix4x4_t, matrix4x4_t) = (std::mem::zeroed(), std::mem::zeroed());
        if !model.is_null() {
            let a = fvec(prog, touch, fo.angles);
            Matrix4x4_CreateFromQuakeEntity(&mut m, o[0] as f64, o[1] as f64, o[2] as f64, a[0] as f64, a[1] as f64, a[2] as f64, 1.0);
        } else {
            Matrix4x4_CreateTranslate(&mut m, o[0] as f64, o[1] as f64, o[2] as f64);
        }
        Matrix4x4_Invert_Simple(&mut im, &m);
        let tmins = fvec(prog, touch, fo.mins);
        let tmaxs = fvec(prog, touch, fo.maxs);
        let sv = (*touch).priv_.server;
        let fb = (*sv).frameblend.as_ptr();
        let sk = std::ptr::addr_of!((*sv).skeleton);
        match mode {
            MODE_POINT => {
                if monster {
                    Collision_ClipToGenericEntity(&mut tr, model, fb, sk, tmins.as_ptr(), tmaxs.as_ptr(), bodysupercontents, &mut m, &mut im, clipstart.as_ptr(), clipmins2.as_ptr(), clipmaxs2.as_ptr(), clipstart.as_ptr(), hit, skip, skipmat, 0.0);
                } else {
                    Collision_ClipPointToGenericEntity(&mut tr, model, fb, sk, tmins.as_ptr(), tmaxs.as_ptr(), bodysupercontents, &mut m, &mut im, clipstart.as_ptr(), hit, skip, skipmat);
                }
            }
            MODE_LINE => {
                if type_ == MOVE_MISSILE && monster {
                    Collision_ClipToGenericEntity(&mut tr, model, fb, sk, tmins.as_ptr(), tmaxs.as_ptr(), bodysupercontents, &mut m, &mut im, clipstart.as_ptr(), clipmins2.as_ptr(), clipmaxs2.as_ptr(), clipend.as_ptr(), hit, skip, skipmat, extend);
                } else {
                    Collision_ClipLineToGenericEntity(&mut tr, model, fb, sk, tmins.as_ptr(), tmaxs.as_ptr(), bodysupercontents, &mut m, &mut im, clipstart.as_ptr(), clipend.as_ptr(), hit, skip, skipmat, extend, hitsurfaces);
                }
            }
            _ => {
                let (a, b) = if monster { (clipmins2, clipmaxs2) } else { (clipmins, clipmaxs) };
                Collision_ClipToGenericEntity(&mut tr, model, fb, sk, tmins.as_ptr(), tmaxs.as_ptr(), bodysupercontents, &mut m, &mut im, clipstart.as_ptr(), a.as_ptr(), b.as_ptr(), clipend.as_ptr(), hit, skip, skipmat, extend);
            }
        }
        if ct.fraction > tr.fraction && !hitnetworkentity.is_null() {
            *hitnetworkentity = 0;
        }
        Collision_CombineTraces(&mut ct, &tr, touch as *mut c_void, solid == SOLID_BSP);
    }
    ct
}

/// `CL_GenericHitSuperContentsMask`
///
/// # Safety
/// `passedict` is NULL or an edict of the client VM.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_generic_hit_supercontents_mask(passedict: *const prvm_edict_t) -> i32 {
    if passedict.is_null() {
        return SUPERCONTENTS_SOLID | SUPERCONTENTS_BODY | SUPERCONTENTS_CORPSE;
    }
    let prog = prog();
    let fo = &(*prog).fieldoffsets;
    let m = c_int(ffloat(prog, passedict, fo.dphitcontentsmask));
    if m != 0 {
        return m;
    }
    let solid = ffloat(prog, passedict, fo.solid);
    if solid == SOLID_SLIDEBOX {
        if c_int(ffloat(prog, passedict, fo.flags)) & FL_MONSTER != 0 {
            SUPERCONTENTS_SOLID | SUPERCONTENTS_BODY | SUPERCONTENTS_MONSTERCLIP
        } else {
            SUPERCONTENTS_SOLID | SUPERCONTENTS_BODY | SUPERCONTENTS_PLAYERCLIP
        }
    } else if solid == SOLID_CORPSE || solid == SOLID_TRIGGER {
        SUPERCONTENTS_SOLID | SUPERCONTENTS_BODY
    } else {
        SUPERCONTENTS_SOLID | SUPERCONTENTS_BODY | SUPERCONTENTS_CORPSE
    }
}
