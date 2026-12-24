// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_input.c (CL_ClientMovement_Unstick, _UpdateStatus, _Move) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The predicted player as a box in the world: getting unstuck, finding ground and water, and moving along a velocity
//! with steps and walls. The server does the same with its own copy of this code, so any difference shows as jitter.

use super::*;
use crate::sys::usercmd_t;

/// cl_clientmovement_state_t
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Mover {
    /// the edict that traces ignore, null for the player (CSQC may predict others)
    ent: *mut prvm_edict_s,
    pub(super) origin: Vec3,
    pub(super) velocity: Vec3,
    pub(super) mins: Vec3,
    maxs: Vec3,
    pub(super) onground: bool,
    pub(super) crouched: bool,
    /// SUPERCONTENTS_*
    pub(super) watertype: c_int,
    /// waterlevel_t: 0 none, 1 feet, 2 swimming, 3 submerged
    pub(super) waterlevel: c_int,
    /// seconds left of a jump out of water, in which nothing changes the velocity
    pub(super) waterjumptime: f32,
    pub(super) cmd: usercmd_t,
}

const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<Mover>() == 216 && offset_of!(Mover, origin) == 8 && offset_of!(Mover, velocity) == 20);
    assert!(offset_of!(Mover, mins) == 32 && offset_of!(Mover, maxs) == 44 && offset_of!(Mover, onground) == 56);
    assert!(offset_of!(Mover, crouched) == 57 && offset_of!(Mover, watertype) == 60 && offset_of!(Mover, waterlevel) == 64);
    assert!(offset_of!(Mover, waterjumptime) == 68 && offset_of!(Mover, cmd) == 72);
};

/// xrs_clinput_trace_t: the part of trace_t that is used here
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Trace {
    pub(super) fraction: f64,
    endpos: [f64; 3],
    normal: Vec3,
    pub(super) startsolid: bool,
}

const _: () = assert!(size_of::<Trace>() == 48 && core::mem::offset_of!(Trace, startsolid) == 44);

const SOLID: c_int = 0x001;
const BODY: c_int = 0x020;
const PLAYERCLIP: c_int = 0x100;
/// SUPERCONTENTS_LIQUIDSMASK
const LIQUIDS: c_int = 0x00e;
/// what stops a player
const WALLS: c_int = SOLID | BODY | PLAYERCLIP;

/// how steep a floor can be
const FLOOR: f64 = 0.7;

/// Where to look for a free place when stuck, in this order.
#[rustfmt::skip]
const OFFSETS: [Vec3; 27] = [
    [ 0.000,  0.000,  0.000],
    [ 0.000,  0.000,  0.125], [ 0.000,  0.000, -0.125],
    [-0.125,  0.000,  0.000], [ 0.125,  0.000,  0.000],
    [ 0.000, -0.125,  0.000], [ 0.000,  0.125,  0.000],
    [-0.125, -0.125,  0.000], [ 0.125, -0.125,  0.000],
    [-0.125,  0.125,  0.000], [ 0.125,  0.125,  0.000],
    [-0.125,  0.000,  0.125], [ 0.125,  0.000,  0.125],
    [ 0.000, -0.125,  0.125], [ 0.000,  0.125,  0.125],
    [-0.125, -0.125,  0.125], [ 0.125, -0.125,  0.125],
    [-0.125,  0.125,  0.125], [ 0.125,  0.125,  0.125],
    [-0.125,  0.000, -0.125], [ 0.125,  0.000, -0.125],
    [ 0.000, -0.125, -0.125], [ 0.000,  0.125, -0.125],
    [-0.125, -0.125, -0.125], [ 0.125, -0.125, -0.125],
    [-0.125,  0.125, -0.125], [ 0.125,  0.125, -0.125],
];

const NO_TRACE: Trace = Trace { fraction: 0.0, endpos: [0.0; 3], normal: [0.0; 3], startsolid: false };

#[inline]
unsafe fn trace_box(ent: *mut prvm_edict_s, start: &Vec3, mins: &Vec3, maxs: &Vec3, end: &Vec3, mask: c_int) -> Trace {
    let mut out = NO_TRACE;
    xrs_clinput_trace_box(&mut out, start.as_ptr(), mins.as_ptr(), maxs.as_ptr(), end.as_ptr(), ent, mask);
    out
}

/// a double as the C stores it into a vec3_t
#[inline(always)]
fn to_vec3(v: &[f64; 3]) -> Vec3 {
    [v[0] as f32, v[1] as f32, v[2] as f32]
}

impl Mover {
    /// no player yet
    pub(super) fn zeroed() -> Self {
        // SAFETY: numbers, bools and a pointer: all zero is valid
        unsafe { core::mem::zeroed() }
    }

    /// moves this player's box
    unsafe fn trace(&self, start: &Vec3, end: &Vec3) -> Trace {
        trace_box(self.ent, start, &self.mins, &self.maxs, end, WALLS)
    }

    /// the ground below the next step: the player's box in QuakeWorld, else a line
    pub(super) unsafe fn trace_edge(&self, start: &Vec3, end: &Vec3, quakeworld: bool) -> Trace {
        if quakeworld {
            return self.trace(start, end);
        }
        let mut out = NO_TRACE;
        xrs_clinput_trace_line(&mut out, start.as_ptr(), end.as_ptr(), self.ent, WALLS);
        out
    }

    /// what liquid is at a point, and whether it is in a wall
    unsafe fn point(&self, p: &Vec3) -> (c_int, bool) {
        let mut startsolid = false;
        let contents = xrs_clinput_point(p.as_ptr(), self.ent, &mut startsolid);
        (contents & LIQUIDS, startsolid)
    }

    pub(super) unsafe fn point_solid(&self, p: &Vec3) -> bool {
        self.point(p).1
    }

    /// velocity without its part along `normal` (`f` is that part)
    fn clip_velocity(&mut self, f: f32, normal: &Vec3) {
        self.velocity = ma(&self.velocity, -f, normal);
    }

    /// CL_ClientMovement_Unstick: the first of 27 places where the crouching box is free, if any
    unsafe fn unstick(&mut self, cl: *const client_state_t) {
        let (mins, maxs) = ((*cl).playercrouchmins, (*cl).playercrouchmaxs);
        for o in &OFFSETS {
            let place = [o[0] + self.origin[0], o[1] + self.origin[1], o[2] + self.origin[2]];
            if !trace_box(self.ent, &place, &mins, &maxs, &place, SOLID | PLAYERCLIP).startsolid {
                self.origin = place;
                return;
            }
        }
    }

    /// CL_ClientMovement_UpdateStatus: crouching, ground and water at the place where the player is
    ///
    /// # Safety
    /// `cl` is the client's state, with a world to trace in.
    pub(super) unsafe fn update_status(&mut self, cl: *const client_state_t) {
        self.unstick(cl);

        if self.cmd.crouch {
            self.crouched = true;
        } else if self.crouched {
            // standing up needs room
            let (mins, maxs) = ((*cl).playerstandmins, (*cl).playerstandmaxs);
            if !trace_box(self.ent, &self.origin, &mins, &maxs, &self.origin, WALLS).startsolid {
                self.crouched = false;
            }
        }
        (self.mins, self.maxs) = if self.crouched { ((*cl).playercrouchmins, (*cl).playercrouchmaxs) } else { ((*cl).playerstandmins, (*cl).playerstandmaxs) };

        let o = self.origin;
        let ground = self.trace(&[o[0], o[1], o[2] + 1.0], &[o[0], o[1], o[2] - 1.0]);
        self.onground = ground.fraction < 1.0 && ground.normal[2] as f64 > FLOOR;
        if self.onground {
            // the impact comes in the next move: clip the velocity now, but only when falling
            let f = dot(&self.velocity, &ground.normal);
            if f < 0.0 {
                self.clip_velocity(f, &ground.normal);
            }
        }

        // water at the feet, the middle and the eyes
        let mut p = [o[0], o[1], o[2] + self.mins[2] + 1.0];
        self.waterlevel = 0;
        self.watertype = self.point(&p).0;
        if self.watertype != 0 {
            self.waterlevel = 1;
            p[2] = o[2] + (self.mins[2] + self.maxs[2]) * 0.5;
            if self.point(&p).0 != 0 {
                self.waterlevel = 2;
                p[2] = o[2] + 22.0;
                if self.point(&p).0 != 0 {
                    self.waterlevel = 3;
                }
            }
        }

        if self.onground || self.velocity[2] <= 0.0 || self.waterjumptime <= 0.0 {
            self.waterjumptime = 0.0;
        }
    }

    /// CL_ClientMovement_Move: along the velocity for the time of the move, over steps and along walls
    ///
    /// # Safety
    /// As `update_status`.
    pub(super) unsafe fn slide(&mut self, cl: *const client_state_t) {
        self.update_status(cl);
        let before = self.velocity;
        let mut t = self.cmd.frametime;
        for _ in 0..8 {
            if !(dot(&self.velocity, &self.velocity) > 0.0) {
                break;
            }
            // in double, as t is one
            let to = |i: usize| (self.origin[i] as f64 + t * self.velocity[i] as f64) as f32;
            let end = [to(0), to(1), to(2)];
            let mut trace = self.trace(&self.origin, &end);
            if trace.fraction < 1.0 && trace.normal[2] == 0.0 {
                // a wall or a step: the same move higher up, and down from there
                let high = self.origin[2] + (*cl).movevars_stepheight;
                let up = self.trace(&[self.origin[0], self.origin[1], high], &[end[0], end[1], high]);
                if !up.startsolid {
                    let from = to_vec3(&up.endpos);
                    let down = self.trace(&from, &[from[0], from[1], self.origin[2]]);
                    // if that got anywhere else
                    if (down.endpos[0] - trace.endpos[0]).abs() >= 0.03125 || (down.endpos[1] - trace.endpos[1]).abs() >= 0.03125 {
                        trace = up;
                        trace.endpos = down.endpos;
                    }
                }
            }

            if trace.fraction >= 0.001 {
                self.origin = to_vec3(&trace.endpos);
            }
            if trace.fraction == 1.0 {
                break;
            }
            if trace.normal[2] as f64 > FLOOR {
                self.onground = true;
            }
            t -= t * trace.fraction;
            let f = dot(&self.velocity, &trace.normal);
            self.clip_velocity(f, &trace.normal);
        }
        if self.waterjumptime > 0.0 {
            self.velocity = before;
        }
    }
}
