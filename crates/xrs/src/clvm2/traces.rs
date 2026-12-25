// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/clvm_cmds.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What asks the world: traces, contents, light, the visible set; and light styles.

use super::entities::usable;
use super::vm::*;
use crate::sys::{prvm_edict_t, trace_t};
use core::ffi::{c_char, c_int};
use core::mem::MaybeUninit;
use core::ptr::null_mut;

// how CL_TracePoint and so on call it
const POINT: c_int = 0;
const LINE: c_int = 1;
const BOX: c_int = 2;

// MOVE_*
pub(super) const MOVE_NORMAL: c_int = 0;
pub(super) const MOVE_NOMONSTERS: c_int = 1;
const MOVE_WORLDONLY: c_int = 3;

// FL_*, SUPERCONTENTS_*
pub(super) const FL_ONGROUND: c_int = 512;
const SOLID_OR_BODY: c_int = 1 | 32;

/// what a trace moves, and what stops it
pub(super) struct Mover {
    /// is not hit itself
    pub ent: *mut prvm_edict_t,
    /// MOVE_*
    pub kind: c_int,
    /// CL_GenericHitSuperContentsMask(ent)
    pub mask: c_int,
    pub extend: f32,
    /// also what only the server has: map models, players
    pub networkbrushmodels: bool,
    pub networkplayers: bool,
}

impl Mover {
    /// for a move of an entity itself
    pub unsafe fn of(ent: *mut prvm_edict_t, kind: c_int) -> Self {
        Self { ent, kind, mask: (env().hitmask)(ent), extend: (*env().extendmove).value, networkbrushmodels: true, networkplayers: kind == MOVE_NORMAL }
    }
    /// CL_TraceLine, with surfaces or not
    #[inline(always)]
    pub unsafe fn line(&self, start: &Vec3, end: &Vec3, networkentity: *mut c_int) -> trace_t {
        self.trace(LINE, start, start, start, end, networkentity)
    }
    /// CL_TraceBox
    #[inline(always)]
    pub unsafe fn sweep(&self, start: &Vec3, mins: &Vec3, maxs: &Vec3, end: &Vec3, networkentity: *mut c_int) -> trace_t {
        self.trace(BOX, start, mins, maxs, end, networkentity)
    }
    #[inline(always)]
    unsafe fn trace(&self, mode: c_int, start: &Vec3, mins: &Vec3, maxs: &Vec3, end: &Vec3, networkentity: *mut c_int) -> trace_t {
        let mut out = MaybeUninit::<trace_t>::uninit();
        let (start, mins, maxs, end) = (start.as_ptr(), mins.as_ptr(), maxs.as_ptr(), end.as_ptr());
        (env().trace)(out.as_mut_ptr(), mode, start, mins, maxs, end, self.kind, self.ent, self.mask, 0, 0, self.extend, self.networkbrushmodels, self.networkplayers, networkentity, true, false);
        out.assume_init()
    }
}

/// CL_PointSuperContents
pub(super) unsafe fn point_contents(point: &Vec3) -> c_int {
    let mut out = MaybeUninit::<trace_t>::uninit();
    let kind = if on(env().swiminbmodels) { MOVE_NOMONSTERS } else { MOVE_WORLDONLY };
    let p = point.as_ptr();
    (env().trace)(out.as_mut_ptr(), POINT, p, p, p, p, kind, null_mut(), 0, 0, 0, 0.0, true, false, null_mut(), false, false);
    out.assume_init().startsupercontents
}

/// trace.endpos as the C stores it in a vector
#[inline(always)]
pub(super) fn endpos(trace: &trace_t) -> Vec3 {
    trace.endpos.map(|x| x as f32)
}

/// the number of the entity a trace hit, of the world if it was one that only the server has. (There the C computes a
/// number from the null pointer.)
#[inline(always)]
pub(super) unsafe fn hit_entity(vm: Vm, trace: &trace_t) -> c_int {
    if trace.ent.is_null() { 0 } else { vm.num_for(trace.ent.cast()) }
}

/// VM_SetTraceGlobals and trace_networkentity
pub(super) unsafe fn set_globals(vm: Vm, trace: &trace_t, networkentity: c_int) {
    let flag = |b: bool| b as i32 as f32;
    *global!(vm, trace_allsolid) = flag(trace.allsolid);
    *global!(vm, trace_startsolid) = flag(trace.startsolid);
    *global!(vm, trace_fraction) = trace.fraction as f32;
    *global!(vm, trace_inwater) = flag(trace.inwater);
    *global!(vm, trace_inopen) = flag(trace.inopen);
    set3(global!(vm, trace_endpos), endpos(trace));
    let plane = trace.plane.normal_and_dist;
    set3(global!(vm, trace_plane_normal), [plane[0], plane[1], plane[2]]);
    *global!(vm, trace_plane_dist) = plane[3];
    *global!(vm, trace_ent).cast::<c_int>() = hit_entity(vm, trace);
    *global!(vm, trace_dpstartcontents) = trace.startsupercontents as f32;
    *global!(vm, trace_dphitcontents) = trace.hitsupercontents as f32;
    *global!(vm, trace_dphitq3surfaceflags) = trace.hitq3surfaceflags as f32;
    let texture = trace.hittexture;
    *global!(vm, trace_dphittexturename).cast::<c_int>() = if texture.is_null() {
        0
    } else {
        let name: *const c_char = (&raw const (*texture).name).cast();
        vm.tempstring(name, core::ffi::CStr::from_ptr(name).count_bytes())
    };
    *global!(vm, trace_networkentity) = networkentity as f32;
}

/// what QuakeC's own traces hit: with MOVE_WORLDONLY and MOVE_NOMONSTERS less of what only the server has
#[inline(always)]
unsafe fn asked_for(ent: *mut prvm_edict_t, kind: c_int, extend: f32) -> Mover {
    let networkbrushmodels = kind != MOVE_WORLDONLY;
    Mover { ent, kind, mask: (env().hitmask)(ent), extend, networkbrushmodels, networkplayers: networkbrushmodels && kind != MOVE_NOMONSTERS }
}
#[inline(always)]
fn has_nan(a: Vec3, b: Vec3) -> bool {
    a.iter().chain(&b).any(|x| x.is_nan())
}

/// #16 void(vector v1, vector v2, float movetype, entity ignore) traceline
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_traceline(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_traceline", 4, 4);
    (*(*prog).xfunction).builtinsprofile += 30.0;
    let (start, end) = (vm.vector(PARM0), vm.vector(PARM1));
    let kind = vm.float_int(PARM2);
    let ent = edict!(vm, vm.int(PARM3));
    if has_nan(start, end) {
        let ([a, b, c], [d, e, f]) = (start.map(f64::from), end.map(f64::from));
        vm.error()(c"%s: NAN errors detected in traceline('%f %f %f', '%f %f %f', %i, entity %i)\n".as_ptr(), (*prog).name, a, b, c, d, e, f, kind, vm.num_for(ent));
    }
    let mut networkentity = 0;
    let trace = asked_for(ent, kind, (*env().extendtraceline).value).line(&start, &end, &mut networkentity);
    set_globals(vm, &trace, networkentity);
}

/// #90 void(vector v1, vector min, vector max, vector v2, float nomonsters, entity forent) tracebox
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_tracebox(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_tracebox", 6, 8);
    (*(*prog).xfunction).builtinsprofile += 30.0;
    let (start, mins, maxs, end) = (vm.vector(PARM0), vm.vector(PARM1), vm.vector(PARM2), vm.vector(PARM3));
    let kind = vm.float_int(PARM4);
    let ent = edict!(vm, vm.int(PARM5));
    if has_nan(start, end) {
        let [s, l, h, e] = [start, mins, maxs, end].map(|v| v.map(f64::from));
        let text = c"%s: NAN errors detected in tracebox('%f %f %f', '%f %f %f', '%f %f %f', '%f %f %f', %i, entity %i)\n";
        vm.error()(text.as_ptr(), (*prog).name, s[0], s[1], s[2], l[0], l[1], l[2], h[0], h[1], h[2], e[0], e[1], e[2], kind, vm.num_for(ent));
    }
    let mut networkentity = 0;
    let trace = asked_for(ent, kind, (*env().extendtracebox).value).sweep(&start, &mins, &maxs, &end, &mut networkentity);
    set_globals(vm, &trace, networkentity);
}

/// #64 void(entity ent, entity ignore) tracetoss: where it lands. The C moves the entity itself and then back, which
/// nothing sees.
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_tracetoss(prog: *mut Prog) {
    /// seconds
    const STEP: f64 = 0.05;
    let vm = Vm(prog);
    (*(*prog).xfunction).builtinsprofile += 600.0;
    parms!(vm, "VM_CL_tracetoss", 2);
    let ent = edict!(vm, vm.int(PARM0));
    if ent == (*prog).edicts {
        warning!(vm, c"tracetoss: can not use world entity\n");
        return;
    }
    // (the entity to ignore isn't used, but has to be one)
    edict!(vm, vm.int(PARM1));

    let mut gravity = *field!(vm, ent, gravity);
    if gravity == 0.0 {
        gravity = 1.0;
    }
    gravity = (gravity as f64 * ((*env().cl).movevars_gravity as f64 * STEP)) as f32;
    let (mins, maxs) = (get3(field!(vm, ent, mins)), get3(field!(vm, ent, maxs)));
    let mut origin = get3(field!(vm, ent, origin));
    let mut velocity = get3(field!(vm, ent, velocity));
    let mover = Mover::of(ent, MOVE_NORMAL);
    // never more than 10 seconds
    let mut left = 200;
    let trace = loop {
        velocity[2] -= gravity;
        let end = core::array::from_fn(|i| origin[i] + (velocity[i] as f64 * STEP) as f32);
        let trace = mover.sweep(&origin, &mins, &maxs, &end, null_mut());
        left -= 1;
        if trace.fraction < 1.0 || left == 0 {
            break trace;
        }
        origin = endpos(&trace);
    };
    set_globals(vm, &trace, 0);
}

/// #34 float() droptofloor
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_droptofloor(prog: *mut Prog) {
    let vm = Vm(prog);
    // (two parameters in the wrong prototype of id1's defs.qc)
    parms!(vm, "VM_CL_droptofloor", 0, 2);
    vm.return_float(0.0);
    let ent = edict!(vm, *global!(vm, self_).cast::<c_int>());
    if !usable(vm, ent, c"droptofloor", c"modify") {
        return;
    }
    let world = (*env().cl).worldmodel;
    if world.is_null() {
        // the C crashes
        return;
    }
    let start = get3(field!(vm, ent, origin));
    let mut end = start;
    end[2] -= if (*world).brush.isq3bsp {
        4096.0
    } else if (*world).brush.isq2bsp {
        128.0
    } else {
        256.0
    };
    let trace = Mover::of(ent, MOVE_NORMAL).sweep(&start, &get3(field!(vm, ent, mins)), &get3(field!(vm, ent, maxs)), &end, null_mut());
    if trace.fraction != 1.0 {
        set3(field!(vm, ent, origin), endpos(&trace));
        let flags = field!(vm, ent, flags);
        *flags = (float_to_int(*flags) | FL_ONGROUND) as f32;
        *field!(vm, ent, groundentity).cast::<c_int>() = hit_entity(vm, &trace);
        vm.return_float(1.0);
    }
}

/// Has a box ground under it, without holes and with no more than stairs? Quick if all corners are above something solid.
pub(super) unsafe fn on_ground(vm: Vm, ent: *mut prvm_edict_t, kind: c_int) -> bool {
    let (origin, mins, maxs) = (get3(field!(vm, ent, origin)), get3(field!(vm, ent, mins)), get3(field!(vm, ent, maxs)));
    let mins: Vec3 = core::array::from_fn(|i| origin[i] + mins[i]);
    let maxs: Vec3 = core::array::from_fn(|i| origin[i] + maxs[i]);
    let corners = [[mins[0], mins[1]], [mins[0], maxs[1]], [maxs[0], mins[1]], [maxs[0], maxs[1]]];
    let below = mins[2] - 1.0;
    let mut solid = true;
    for [x, y] in corners {
        solid = solid && point_contents(&[x, y, below]) & SOLID_OR_BODY != 0;
    }
    if solid {
        return true;
    }

    let step = (*env().stepheight).value;
    let mover = Mover::of(ent, kind);
    let down = |x: f32, y: f32| mover.line(&[x, y, mins[2]], &[x, y, mins[2] - 2.0 * step], null_mut());
    // the middle within two steps, and the corners no more than one below it
    let middle = |i: usize| ((mins[i] + maxs[i]) as f64 * 0.5) as f32;
    let trace = down(middle(0), middle(1));
    if trace.fraction == 1.0 {
        return false;
    }
    let mid = trace.endpos[2] as f32;
    for [x, y] in corners {
        let trace = down(x, y);
        if trace.fraction == 1.0 || mid as f64 - trace.endpos[2] > step as f64 {
            return false;
        }
    }
    true
}

/// #40 float(entity e) checkbottom
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_checkbottom(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_checkbottom", 1);
    let ent = edict!(vm, vm.int(PARM0));
    vm.return_float(0.0);
    vm.return_float(on_ground(vm, ent, MOVE_NORMAL) as i32 as f32);
}

/// #41 float(vector v) pointcontents
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_pointcontents(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_pointcontents", 1);
    vm.return_float((env().native_contents)(point_contents(&vm.vector(PARM0))) as f32);
}

/// #240 float(vector viewpos, entity viewee) checkpvs: 0 invisible, 1 maybe not, 2 viewpos is nowhere, 3 the map can't
/// say, 4 a free entity
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_checkpvs(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_checkpvs", 2);
    let viewpos = vm.vector(PARM0);
    let ent = edict!(vm, vm.int(PARM1));
    if (*ent).free {
        warning!(vm, c"checkpvs: can not check free entity\n");
        vm.return_float(4.0);
        return;
    }
    let world = (*env().cl).worldmodel;
    vm.return_float('result: {
        if world.is_null() {
            break 'result 3.0;
        }
        let (Some(pvs_at), Some(touching)) = ((*world).brush.GetPVS, (*world).brush.BoxTouchingPVS) else { break 'result 3.0 };
        let pvs = pvs_at(world, viewpos.as_ptr());
        if pvs.is_null() {
            break 'result 2.0;
        }
        let (origin, mins, maxs) = (get3(field!(vm, ent, origin)), get3(field!(vm, ent, mins)), get3(field!(vm, ent, maxs)));
        let mins: Vec3 = core::array::from_fn(|i| origin[i] + mins[i]);
        let maxs: Vec3 = core::array::from_fn(|i| origin[i] + maxs[i]);
        touching(world, pvs, mins.as_ptr(), maxs.as_ptr()) as f32
    });
}

/// #92 vector(vector org[, float lpflag]) getlight
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_getlight(prog: *mut Prog) {
    let vm = Vm(prog);
    // LP_LIGHTMAP
    let flags = if vm.argc() >= 2 { vm.float_int(PARM1) } else { 1 };
    parms!(vm, "VM_CL_getlight", 1, 3);
    let point = vm.vector(PARM0);
    let (mut ambient, mut diffuse, mut dir) = ([0.0f32; 3], [0.0f32; 3], [0.0f32; 3]);
    (env().lightpoint)(ambient.as_mut_ptr(), diffuse.as_mut_ptr(), dir.as_mut_ptr(), point.as_ptr(), flags, *env().lightmapintensity, *env().ambientintensity);
    vm.return_vector(core::array::from_fn(|i| (ambient[i] as f64 + 0.5 * diffuse[i] as f64) as f32));
    set3(global!(vm, getlight_ambient), ambient);
    set3(global!(vm, getlight_diffuse), diffuse);
    set3(global!(vm, getlight_dir), dir);
}

/// #35 void(float style, string value) lightstyle
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_lightstyle(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_lightstyle", 2);
    let i = vm.float_int(PARM0);
    let pattern = vm.string(PARM1);
    let cl = env().cl;
    // (the C writes in front of the styles for negative numbers)
    if i < 0 || i >= (*cl).max_lightstyle {
        warning!(vm, c"VM_CL_lightstyle >= MAX_LIGHTSTYLES\n");
        return;
    }
    let style = &mut *(*cl).lightstyle.offset(i as isize);
    style.length = strlcpy(style.map.as_mut_ptr(), pattern, style.map.len(), c"VM_CL_lightstyle") as c_int;
}
