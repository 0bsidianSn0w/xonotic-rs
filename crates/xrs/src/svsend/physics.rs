// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_user.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Player movement as Quake has it, for games without SV_PlayerPhysics in their QuakeC; the ideal pitch for slopes

use super::edict::{execute_for, prog, Ed, V3};
use super::engine::*;
use super::num::*;
use super::*;
use crate::clents::angles::calc_roll;
use crate::particles::verts::sin_cos;
use crate::sys::{trace_t, usercmd_t};

const MOVE_NOMONSTERS: c_int = 1;
const SUPERCONTENTS_SOLID: c_int = 1;
/// (a double in the C)
const ON_EPSILON: f64 = 0.1;

unsafe fn trace_line(start: &V3, end: &V3, ent: Ed, hit: c_int) -> trace_t {
    SV_TraceLine(start.as_ptr(), end.as_ptr(), MOVE_NOMONSTERS, ent, hit, 0, 0, collision_extendmovelength.value)
}

/// SV_SetIdealPitch: looks for stairs or a slope in front of host_client
pub(super) unsafe fn set_ideal_pitch() {
    const STEPS: usize = 6;
    let ent = (*host()).edict;
    if int(*ent.flags()) & FL_ONGROUND == 0 {
        return;
    }
    let angle = ((*ent.angles())[1] as f64 * core::f64::consts::PI * 2.0 / 360.0) as f32;
    let (sin, cos) = sin_cos(angle as f64);
    let (sin, cos) = (sin as f32, cos as f32);

    let mut z = [0.0f32; STEPS];
    for (i, z) in z.iter_mut().enumerate() {
        let origin = *ent.origin();
        let distance = (i + 3) as f32;
        let top = [origin[0] + cos * distance * 12.0, origin[1] + sin * distance * 12.0, origin[2] + (*ent.view_ofs())[2]];
        let bottom = [top[0], top[1], top[2] - 160.0];
        let tr = trace_line(&top, &bottom, ent, SUPERCONTENTS_SOLID);
        // a wall, or a drop: leave it as it is
        if tr.startsolid || tr.fraction == 1.0 {
            return;
        }
        *z = (top[2] as f64 + tr.fraction * (bottom[2] - top[2]) as f64) as f32;
    }

    let flat = |x: f32| x as f64 > -ON_EPSILON && (x as f64) < ON_EPSILON;
    let mut dir = 0.0;
    let mut steps = 0;
    for j in 1..STEPS {
        let step = z[j] - z[j - 1];
        if flat(step) {
            continue;
        }
        // up and down, or steps of different heights
        let change = (step - dir) as f64;
        if dir != 0.0 && (change > ON_EPSILON || change < -ON_EPSILON) {
            return;
        }
        steps += 1;
        dir = step;
    }
    if dir == 0.0 {
        *ent.idealpitch() = 0.0;
    } else if steps >= 2 {
        *ent.idealpitch() = -dir * sv_idealpitchscale.value;
    }
}

/// SV_SetIdealPitch
///
/// # Safety
/// host_client is a client with an entity.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_setidealpitch() {
    set_ideal_pitch();
}

/// VectorNormalizeLength: the unit vector and the length
fn normalize_length(v: &V3) -> (V3, f32) {
    let length = (dot(v, v) as f64).sqrt() as f32;
    (if length != 0.0 { scale(v, 1.0 / length) } else { *v }, length)
}

fn length(v: &V3) -> f32 {
    (dot(v, v) as f64).sqrt() as f32
}

/// the forward and right vectors of AngleVectors
fn forward_right(angles: &V3) -> (V3, V3) {
    (crate::clents::angles::forward_up(angles).0, crate::clents::angles::right(angles))
}

/// One movement command of a player, applied to its velocity
struct Mover {
    ent: Ed,
    cmd: usercmd_t,
}

impl Mover {
    /// SV_UserFriction
    unsafe fn friction(&self) {
        let velocity = *self.ent.velocity();
        let speed = ((velocity[0] * velocity[0] + velocity[1] * velocity[1]) as f64).sqrt() as f32;
        if speed == 0.0 {
            return;
        }
        // more at an edge, with nothing in front
        let origin = *self.ent.origin();
        let start = [origin[0] + velocity[0] / speed * 16.0, origin[1] + velocity[1] / speed * 16.0, origin[2] + (*self.ent.mins())[2]];
        let stop = [start[0], start[1], start[2] - 34.0];
        let trace = trace_line(&start, &stop, self.ent, SV_GenericHitSuperContentsMask(self.ent));
        let friction = if trace.fraction == 1.0 { sv_friction.value * sv_edgefriction.value } else { sv_friction.value };

        let control = if speed < sv_stopspeed.value { sv_stopspeed.value } else { speed };
        let newspeed = (speed as f64 - sv.frametime * control as f64 * friction as f64) as f32;
        let newspeed = if newspeed < 0.0 { 0.0 } else { newspeed / speed };
        *self.ent.velocity() = scale(&*self.ent.velocity(), newspeed);
    }

    /// Adds up to `accelspeed` in a direction, but no more than to `wishspeed`
    unsafe fn add_speed(&self, wishdir: &V3, wishspeed: f32, accelspeed: f32) {
        let velocity = &mut *self.ent.velocity();
        let addspeed = wishspeed - dot(velocity, wishdir);
        if addspeed <= 0.0 {
            return;
        }
        let accelspeed = if accelspeed > addspeed { addspeed } else { accelspeed };
        *velocity = ma(velocity, accelspeed, wishdir);
    }

    /// SV_AirAccelerate; `wishspeed` is that of the ground
    unsafe fn air_accelerate(&self, wishvel: &V3, wishspeed: f32) {
        let (dir, speed) = normalize_length(wishvel);
        let speed = if speed > sv_maxairspeed.value { sv_maxairspeed.value } else { speed };
        let accelerate = if sv_airaccelerate.value < 0.0 { sv_accelerate.value } else { sv_airaccelerate.value };
        let wanted = if sv_gameplayfix_q2airaccelerate.integer != 0 { speed } else { wishspeed };
        self.add_speed(&dir, speed, ((accelerate * wanted) as f64 * sv.frametime) as f32);
    }

    /// SV_WaterMove
    unsafe fn water_move(&self) {
        let cmd = &self.cmd;
        let (forward, right) = forward_right(&*self.ent.v_angle());
        let mut wishvel: V3 = core::array::from_fn(|i| forward[i] * cmd.forwardmove + right[i] * cmd.sidemove);
        if cmd.forwardmove == 0.0 && cmd.sidemove == 0.0 && cmd.upmove == 0.0 {
            // sinks
            wishvel[2] -= 60.0;
        } else {
            wishvel[2] += cmd.upmove;
        }
        let mut wishspeed = length(&wishvel);
        if wishspeed > sv_maxspeed.value {
            wishvel = scale(&wishvel, sv_maxspeed.value / wishspeed);
            wishspeed = sv_maxspeed.value;
        }
        wishspeed = (wishspeed as f64 * 0.7) as f32;

        let speed = length(&*self.ent.velocity());
        let mut newspeed = 0.0;
        if speed != 0.0 {
            let friction = if sv_waterfriction.value < 0.0 { sv_friction.value } else { sv_waterfriction.value };
            newspeed = (speed as f64 - sv.frametime * speed as f64 * friction as f64) as f32;
            if newspeed < 0.0 {
                newspeed = 0.0;
            }
            *self.ent.velocity() = scale(&*self.ent.velocity(), newspeed / speed);
        }

        if wishspeed == 0.0 {
            return;
        }
        let addspeed = wishspeed - newspeed;
        if addspeed <= 0.0 {
            return;
        }
        // VectorNormalize
        let d = dot(&wishvel, &wishvel);
        let ilength = if d != 0.0 { (1.0 / (d as f64).sqrt()) as f32 } else { d };
        let accelerate = if sv_wateraccelerate.value < 0.0 { sv_accelerate.value } else { sv_wateraccelerate.value };
        let accelspeed = ((accelerate * wishspeed) as f64 * sv.frametime) as f32;
        let accelspeed = if accelspeed > addspeed { addspeed } else { accelspeed };
        *self.ent.velocity() = ma(&*self.ent.velocity(), accelspeed, &scale(&wishvel, ilength));
    }

    /// SV_WaterJump: out of the water, until it is over
    unsafe fn water_jump(&self) {
        let ent = self.ent;
        if sv.time > *ent.teleport_time() as f64 || *ent.waterlevel() == 0.0 {
            *ent.flags() = (int(*ent.flags()) & !FL_WATERJUMP) as f32;
            *ent.teleport_time() = 0.0;
        }
        (*ent.velocity())[0] = (*ent.movedir())[0];
        (*ent.velocity())[1] = (*ent.movedir())[1];
    }

    /// SV_AirMove: walking, falling and flying through walls
    unsafe fn air_move(&self, onground: bool) {
        let ent = self.ent;
        // looking up or down doesn't make walking slower
        let (forward, right) = forward_right(&[0.0, (*ent.angles())[1], 0.0]);
        let mut fmove = self.cmd.forwardmove;
        // not back into a teleporter
        if sv.time < *ent.teleport_time() as f64 && fmove < 0.0 {
            fmove = 0.0;
        }
        let smove = self.cmd.sidemove;
        let mut wishvel: V3 = core::array::from_fn(|i| forward[i] * fmove + right[i] * smove);
        let movetype = *ent.movetype();
        if int(movetype) != MOVETYPE_WALK as c_int {
            wishvel[2] += self.cmd.upmove;
        }
        let (wishdir, mut wishspeed) = normalize_length(&wishvel);
        if wishspeed > sv_maxspeed.value {
            wishvel = scale(&wishvel, sv_maxspeed.value / wishspeed);
            wishspeed = sv_maxspeed.value;
        }

        if movetype == MOVETYPE_NOCLIP {
            *ent.velocity() = wishvel;
        } else if onground {
            self.friction();
            // SV_Accelerate
            self.add_speed(&wishdir, wishspeed, (sv_accelerate.value as f64 * sv.frametime * wishspeed as f64) as f32);
        } else {
            self.air_accelerate(&wishvel, wishspeed);
        }
    }
}

/// One of the view kicks, which fades by `rate` a second
unsafe fn fade(kick: *mut V3, rate: f64) {
    let (dir, len) = normalize_length(&*kick);
    *kick = if len > 0.0 {
        let len = (len as f64 - rate * sv.frametime) as f32;
        scale(&dir, if len < 0.0 { 0.0 } else { len })
    } else {
        dir
    };
}

/// SV_PlayerPhysics: applies the last movement command of host_client to its entity's velocity
///
/// # Safety
/// A server is running, host_client is a client with an entity.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_playerphysics() {
    moves::apply();
    // no NaN
    SV_CheckVelocity((*host()).edict);

    let function = (*prog()).funcoffsets.SV_PlayerPhysics;
    if function != 0 && sv_playerphysicsqc.integer != 0 {
        execute_for((*host()).edict.num(), function, c"QC function SV_PlayerPhysics is missing");
        SV_CheckVelocity((*host()).edict);
        return;
    }

    let ent = (*host()).edict;
    if *ent.movetype() == MOVETYPE_NONE {
        return;
    }
    let onground = int(*ent.flags()) & FL_ONGROUND != 0;
    // DropPunchAngle
    fade(ent.punchangle(), 10.0);
    fade(ent.punchvector(), 20.0);
    if *ent.health() <= 0.0 {
        return;
    }
    let mover = Mover { ent, cmd: (*host()).cmd };

    // others see a third of the pitch, and the lean
    let v_angle = add(&*ent.v_angle(), &*ent.punchangle());
    let roll = calc_roll(&*ent.angles(), &*ent.velocity(), sv_rollangle.value, sv_rollspeed.value) * 4.0;
    let angles = &mut *ent.angles();
    angles[2] = roll;
    if *ent.fixangle() == 0.0 {
        angles[0] = -v_angle[0] / 3.0;
        angles[1] = v_angle[1];
    }

    if int(*ent.flags()) & FL_WATERJUMP != 0 {
        mover.water_jump();
    } else if *ent.waterlevel() >= 2.0 && *ent.movetype() != MOVETYPE_NOCLIP {
        mover.water_move();
    } else {
        mover.air_move(onground);
    }
    SV_CheckVelocity((*host()).edict);
}
