// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/view.c (V_CalcRefdefUsing, V_CalcIntermissionRefdef, V_DriftPitch) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Where the player looks from: the entity's origin at the height of the eyes, smooth on stairs, then either behind
//! the player (chase camera) or from the eyes with the bobbing, kicks and leaning of `gun`.

use super::*;
use crate::clents::angles::{calc_roll, forward_up};
use crate::clents::{boundd, boundf};
use crate::sys::cvar_t;

extern "C" {
    /// CL_TraceLine through the world, the sky (and liquids) stopping it: the end and fraction, and the plane hit
    fn xrs_view_trace(start: *const f32, end: *const f32, liquids: bool, end_and_fraction: *mut [f64; 4], normal: *mut [f32; 3]);
    /// Matrix4x4_QuakeToDuke3D in place: looking up and down by shearing (v_yshearing)
    fn xrs_view_shear(m: *mut Matrix4x4, maxangle: f32);
}

macro_rules! cvars {
    ($($name:ident)*) => {
        /// `xrs_viewcvars_t`: pointers, as most are only read with some settings
        #[repr(C)]
        pub struct ViewCvars {
            $(pub $name: *const cvar_t,)*
        }
        // (those that are switches are read as integers)
        #[allow(dead_code)]
        impl ViewCvars {
            $(
                /// # Safety
                /// the pointers are the engine's cvars
                #[inline(always)]
                pub(super) unsafe fn $name(&self) -> f32 {
                    (*self.$name).value
                }
            )*
        }
        const _: () = assert!(size_of::<ViewCvars>() == [$(stringify!($name)),*].len() * size_of::<usize>());
    };
}
// in the order of xrs_clmain.h
cvars!(viewmodel_scale yshearing stairsmoothspeed smoothviewheight
    chase_active chase_back chase_up chase_pitchangle chase_overhead chase_stevie deathtilt deathtiltangle
    followmodel follow_side_speed follow_side_limit follow_side_highpass1 follow_side_highpass follow_side_lowpass
    follow_up_speed follow_up_limit follow_up_highpass1 follow_up_highpass follow_up_lowpass
    leanmodel lean_side_speed lean_side_limit lean_side_highpass1 lean_side_highpass lean_side_lowpass
    lean_up_speed lean_up_limit lean_up_highpass1 lean_up_highpass lean_up_lowpass
    bob bobcycle bobup bob2 bob2cycle bob2smooth bobfall bobfallcycle bobfallminspeed
    bob_limit bob_limit_heightcheck bob_limit_heightcheck_liquids bob_velocity_limit
    bobmodel bobmodel_side bobmodel_up bobmodel_classic bobmodel_speed viewmodel_quake viewsize
    rollangle rollspeed kicktime
    idlescale ipitch_cycle iyaw_cycle iroll_cycle ipitch_level iyaw_level iroll_level);

/// `xrs_view_t`: what V_CalcRefdefUsing works on
#[repr(C)]
pub struct View {
    pub cl: *mut client_state_t,
    pub cvars: *const ViewCvars,
    /// r_refdef.view.matrix, viewmodelmatrix_nobob, viewmodelmatrix_withbob: results
    pub matrix: *mut Matrix4x4,
    pub gun_nobob: *mut Matrix4x4,
    pub gun_withbob: *mut Matrix4x4,
    /// the view height so far, for cl_smoothviewheight
    pub viewheight: *mut f32,
    /// v_dmg_time: what is left of the kick from damage
    pub damage_time: *mut f32,
    /// whether cl.punchangle is in the view already, when a frame has several
    pub punchangle_applied: *mut c_int,
    pub damage_roll: f32,
    pub damage_pitch: f32,
    pub quakeworld: bool,
    pub goodvsbad2: bool,
}
const _: () = assert!(size_of::<View>() == 80 || cfg!(not(target_pointer_width = "64")));

/// the player's movement as V_CalcRefdefUsing gets it
pub(super) struct Player {
    pub viewangles: [f32; 3],
    pub velocity: [f32; 3],
    pub teleported: bool,
    pub onground: bool,
    pub jump: bool,
}

pub(super) struct Trace {
    pub end: [f64; 3],
    pub fraction: f64,
    pub normal: [f32; 3],
}

pub(super) unsafe fn trace(start: &[f32; 3], end: &[f32; 3], liquids: bool) -> Trace {
    let (mut e, mut normal) = ([0.0; 4], [0.0; 3]);
    xrs_view_trace(start.as_ptr(), end.as_ptr(), liquids, &mut e, &mut normal);
    Trace { end: [e[0], e[1], e[2]], fraction: e[3], normal }
}

/// Whether a cvar is on as an integer (0.5 isn't).
#[inline(always)]
pub(super) unsafe fn on(cvar: *const cvar_t) -> bool {
    (*cvar).integer != 0
}

/// Matrix4x4_CreateFromQuakeEntity for any scale: the zeros of its simple cases have no sign from the scale
pub(crate) fn place(origin: [f32; 3], angles: [f32; 3], scale: f32) -> Matrix4x4 {
    let mut m = Matrix4x4::from_quake_entity(origin, angles, scale);
    if angles[2] == 0.0 {
        m.m[2][1] = 0.0;
        if angles[0] == 0.0 {
            (m.m[0][2], m.m[1][2], m.m[2][0]) = (0.0, 0.0, 0.0);
            if angles[1] == 0.0 {
                (m.m[0][1], m.m[1][0]) = (0.0, 0.0);
            }
        }
    }
    m
}

/// Matrix4x4_CreateScale
pub(crate) fn scaling(s: f32) -> Matrix4x4 {
    Matrix4x4 { m: [[s, 0.0, 0.0, 0.0], [0.0, s, 0.0, 0.0], [0.0, 0.0, s, 0.0], [0.0, 0.0, 0.0, 1.0]] }
}

/// V_CalcRefdefUsing
///
/// # Safety
/// `v` is filled in from the client; `entmatrix` is the matrix of the player's entity, `viewangles` and `velocity` have
/// 3 floats.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_v_calcrefdef(v: *const View, entmatrix: *const Matrix4x4, viewangles: *const [f32; 3], teleported: bool, onground: bool, jump: bool, viewheight: f32, dead: bool, velocity: *const [f32; 3]) {
    let v = &*v;
    let (cl, c) = (v.cl, &*v.cvars);
    let entmatrix = *entmatrix;
    let player = Player { viewangles: *viewangles, velocity: *velocity, teleported, onground, jump };

    // for the bobbing
    if onground {
        let time = (*cl).movecmd[0].time;
        if !(*cl).oldonground {
            (*cl).hitgroundtime = time;
        }
        (*cl).lastongroundtime = time;
    }
    (*cl).oldonground = onground;
    if !((*cl).calcrefdef_prevtime > (*cl).oldtime) {
        (*cl).calcrefdef_prevtime = (*cl).oldtime;
    }
    let time = (*cl).time;
    let smoothtime = boundd(0.0, time - (*cl).stairsmoothtime, 0.1) as f32;
    (*cl).stairsmoothtime = time;
    if *v.damage_time > 0.0 {
        *v.damage_time = (*v.damage_time as f64 - boundd(0.0, smoothtime as f64, 0.1)) as f32;
    }

    let mut origin = entmatrix.origin();
    let mut angles = player.viewangles;
    if (*cl).intermission != 0 {
        intermission(v, &entmatrix, viewheight);
    } else {
        origin[2] = smooth_stairs(cl, origin[2], smoothtime, c.stairsmoothspeed(), !onground || teleported);
        // QuakeWorld's recoil
        angles[0] += (*cl).qw_weaponkick;

        // the height of the eyes, for crouching at once or bit by bit
        let slow = c.smoothviewheight() as f64;
        let new = boundd(0.0, (time - (*cl).calcrefdef_prevtime) / if 0.0001 > slow { 0.0001 } else { slow }, 1.0) as f32;
        *v.viewheight = *v.viewheight * (1.0 - new) + viewheight * new;
        origin[2] += *v.viewheight;

        let (mut gunorigin, mut gunangles) = ([0.0; 3], [0.0; 3]);
        if c.chase_active() != 0.0 {
            chase(c, v.goodvsbad2, &mut origin, &mut angles);
        } else {
            if dead && on(c.deathtilt) {
                angles[2] = c.deathtiltangle();
            }
            for (o, p) in origin.iter_mut().zip((*cl).punchvector) {
                *o += p;
            }
            if !dead {
                (gunorigin, gunangles) = gun::from_eyes(v, &player, &mut origin, &mut angles);
            }
        }
        // Quake's drunken view
        let idle = c.idlescale();
        if idle != 0.0 {
            let sway = |angle: f32, cycle: f32, level: f32| (angle as f64 + idle as f64 * (time * cycle as f64).sin() * level as f64) as f32;
            angles = [sway(angles[0], c.ipitch_cycle(), c.ipitch_level()), sway(angles[1], c.iyaw_cycle(), c.iyaw_level()), sway(angles[2], c.iroll_cycle(), c.iroll_level())];
        }
        let (shear, scale) = (c.yshearing(), c.viewmodel_scale());
        let mut view = place(origin, angles, 1.0);
        let mut withbob = place(gunorigin, gunangles, scale);
        if shear > 0.0 {
            xrs_view_shear(&mut view, shear);
            xrs_view_shear(&mut withbob, shear);
        }
        *v.matrix = view;
        *v.gun_nobob = view.concat(&scaling(scale));
        *v.gun_withbob = withbob;
        // CSQC places the gun relative to the view
        *(core::ptr::addr_of_mut!((*cl).csqc_viewmodelmatrixfromengine) as *mut Matrix4x4) = view.invert_simple().concat(&withbob);
    }
    (*cl).csqc_vieworiginfromengine = origin;
    (*cl).csqc_viewanglesfromengine = angles;
    (*cl).calcrefdef_prevtime = time;
}

/// V_CalcIntermissionRefdef: a camera that doesn't move
unsafe fn intermission(v: &View, entmatrix: &Matrix4x4, viewheight: f32) {
    let (cl, c) = (&mut *v.cl, &*v.cvars);
    let mut view = if v.quakeworld {
        place(cl.qw_intermission_origin, cl.qw_intermission_angles, 1.0)
    } else {
        let mut m = *entmatrix;
        // (Matrix4x4_AdjustOrigin, which adds 0 to the others)
        m.m[0][3] += 0.0;
        m.m[1][3] += 0.0;
        m.m[2][3] += viewheight;
        m
    };
    if c.yshearing() > 0.0 {
        xrs_view_shear(&mut view, c.yshearing());
    }
    let scale = scaling(c.viewmodel_scale());
    *v.matrix = view;
    *v.gun_nobob = view.concat(&scale);
    *v.gun_withbob = *v.gun_nobob;
    *(core::ptr::addr_of_mut!(cl.csqc_viewmodelmatrixfromengine) as *mut Matrix4x4) = scale;
}

/// The height of the player's origin: on the ground it follows steps up and down at a limited speed.
unsafe fn smooth_stairs(cl: *mut client_state_t, z: f32, time: f32, speed: f32, jump: bool) -> f32 {
    let (old, step) = ((*cl).stairsmoothz, (*cl).movevars_stepheight);
    if jump || speed <= 0.0 {
        (*cl).stairsmoothz = z;
        return z;
    }
    let z = if old < z {
        boundf(z - step, old + time * speed, z)
    } else if old > z {
        boundf(z, old - time * speed, z + step)
    } else {
        return z;
    };
    (*cl).stairsmoothz = z;
    z
}

/// The view from behind the player, as far back as there is room.
unsafe fn chase(c: &ViewCvars, goodvsbad2: bool, origin: &mut [f32; 3], angles: &mut [f32; 3]) {
    let (mut back, up) = (c.chase_back(), c.chase_up());
    if on(c.chase_overhead) {
        angles[0] = 0.0;
        let (forward, above) = forward_up(angles);
        let behind: [f32; 3] = core::array::from_fn(|i| origin[i] - forward[i] * back + above[i] * up);
        let mut best = trace(origin, &behind, false).end.map(|x| x as f32);
        // below the lowest ceiling around there
        for x in [-16.0, -8.0, 0.0, 8.0, 16.0] {
            for y in [-16.0, -8.0, 0.0, 8.0, 16.0] {
                let end = trace(origin, &[behind[0] + x, behind[1] + y, behind[2] + 0.0], false).end;
                if best[2] as f64 > end[2] {
                    best[2] = end[2] as f32;
                }
            }
        }
        best[2] -= 8.0;
        *origin = best;
        angles[0] = c.chase_pitchangle();
        return;
    }
    let mut forward = forward_up(angles).0;
    if goodvsbad2 && on(c.chase_stevie) {
        // straight down from high above
        angles[0] = 90.0;
        back = 2048.0;
        forward = [0.0, 0.0, -1.0];
    }
    // a bit further than needed, so that it doesn't snap to a surface at the end of the range
    let dist = -back - 8.0;
    let behind = [origin[0] + forward[0] * dist, origin[1] + forward[1] * dist, origin[2] + forward[2] * dist + up];
    let t = trace(origin, &behind, false);
    *origin = core::array::from_fn(|i| (t.end[i] + (8.0 * forward[i]) as f64 + (4.0 * t.normal[i]) as f64) as f32);
}

impl View {
    /// The kicks and leaning of the view that the gun doesn't have.
    pub(super) unsafe fn kick(&self, player: &Player) -> [f32; 3] {
        let c = &*self.cvars;
        let mut angles = player.viewangles;
        // once per frame, also if the scene is rendered more than once
        if *self.punchangle_applied == 0 {
            for (a, p) in angles.iter_mut().zip((*self.cl).punchangle) {
                *a += p;
            }
            *self.punchangle_applied = 1;
        }
        angles[2] += calc_roll(&player.viewangles, &player.velocity, c.rollangle(), c.rollspeed());
        let left = *self.damage_time;
        if left > 0.0 {
            angles[2] += left / c.kicktime() * self.damage_roll;
            angles[0] += left / c.kicktime() * self.damage_pitch;
        }
        angles
    }
}

/// V_DriftPitch: brings the view back to level (or to what the server says) while no one looks up or down
///
/// # Safety
/// `cl` is the client's state.
#[no_mangle]
pub unsafe extern "C" fn xrs_v_drift_pitch(cl: *mut client_state_t, blocked: bool, forwardspeed: f32, centermove: f32, centerspeed: f32) {
    let cl = &mut *cl;
    if blocked || !cl.onground {
        cl.driftmove = 0.0;
        cl.pitchvel = 0.0;
        return;
    }
    if cl.nodrift {
        // starts once the player has walked for a while
        cl.driftmove = if cl.cmd.forwardmove.abs() < forwardspeed { 0.0 } else { (cl.driftmove as f64 + cl.realframetime) as f32 };
        // V_StartPitchDrift, unless something keeps it from drifting
        if cl.driftmove > centermove && cl.laststop != cl.time {
            cl.pitchvel = centerspeed;
            cl.nodrift = false;
            cl.driftmove = 0.0;
        }
        return;
    }
    let delta = cl.idealpitch - cl.viewangles[0];
    if delta == 0.0 {
        cl.pitchvel = 0.0;
        return;
    }
    let mut step = (cl.realframetime * cl.pitchvel as f64) as f32;
    cl.pitchvel = (cl.pitchvel as f64 + cl.realframetime * centerspeed as f64) as f32;
    let distance = delta.abs();
    if step > distance {
        cl.pitchvel = 0.0;
        step = distance;
    }
    if delta > 0.0 {
        cl.viewangles[0] += step;
    } else if delta < 0.0 {
        cl.viewangles[0] -= step;
    }
}
