// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_input.c (CL_ClientMovement_Physics_*) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! How a move changes the velocity: ground and air acceleration of Quake, QuakeWorld, CPMA, Warsow and Nexuiz, all
//! chosen by cl.movevars. Most values are floats, but frametime is a double, and so is every product with it until it is
//! stored: the `as` in here are the C's promotions, and the results depend on each of them.

use super::mover::Mover;
use super::*;
use crate::clents::angles;
use crate::netchan::channel::PROTOCOL_QUAKEWORLD;
use crate::particles::verts::sin_cos;

// cl.moveflags
const Q2AIRACCELERATE: u32 = 1;
const NOGRAVITYONGROUND: u32 = 2;
const GRAVITYUNAFFECTEDBYTICRATE: u32 = 4;

const SUPERCONTENTS_SLIME: c_int = 4;
const SUPERCONTENTS_LAVA: c_int = 8;

/// AngleVectors of an angle with only a yaw: forward and right. The C also multiplies by the cosine of 0, which is 1.
fn yaw_vectors(yaw: f32) -> (Vec3, Vec3) {
    let (s, c) = sin_cos(yaw as f64 * (core::f64::consts::PI * 2.0 / 360.0));
    ([c as f32, s as f32, -0.0], [s as f32, (-c) as f32, 0.0])
}

/// CL_IsMoveInDirection: 1 for a move exactly at `angle`, down to 0 at 45 degrees from it
fn in_direction(forward: f32, side: f32, angle: f32) -> f32 {
    if forward == 0.0 && side == 0.0 {
        return 0.0;
    }
    const RAD2DEG: f32 = 180.0 / core::f32::consts::PI;
    let angle = (angle as f64 - (side as f64).atan2(forward as f64) * RAD2DEG as f64) as f32;
    let angle = ((anglemod(angle + 180.0) - 180.0) / 45.0) as f32;
    if angle > 1.0 || angle < -1.0 {
        return 0.0;
    }
    (1.0 - (angle as f64).abs()) as f32
}

/// CL_GeomLerp
fn geom_lerp(a: f32, lerp: f32, b: f32) -> f32 {
    if a == 0.0 {
        return if lerp < 1.0 { 0.0 } else { b };
    }
    if b == 0.0 {
        return if lerp > 0.0 { 0.0 } else { a };
    }
    (a as f64 * ((b / a) as f64).abs().powf(lerp as f64)) as f32
}

/// CL_ClientMovement_Physics_AdjustAirAccelQW
fn adjust_airaccel_qw(accelqw: f32, factor: f32) -> f32 {
    let sign = if accelqw < 0.0 { -1.0 } else { 1.0 };
    (sign * boundd(0.000001, 1.0 - (1.0 - (accelqw as f64).abs()) * factor as f64, 1.0)) as f32
}

/// the arguments of CL_ClientMovement_Physics_PM_Accelerate
struct Accelerate {
    wishspeed: f32,
    wishspeed0: f32,
    accel: f32,
    accelqw: f32,
    stretchfactor: f32,
    sidefric: f32,
    speedlimit: f32,
}

impl Mover {
    /// CL_ClientMovement_Physics_Swim
    unsafe fn swim(&mut self, env: &Env) {
        let cl = env.client;
        // jumping out of the water at an edge, as in QuakeWorld
        if self.cmd.jump && self.waterlevel == 2 && self.velocity[2] >= -180.0 {
            let (forward, _) = yaw_vectors(self.cmd.viewangles[YAW]);
            let mut spot = ma(&self.origin, 24.0, &forward);
            spot[2] += 8.0;
            if self.point_solid(&spot) {
                spot[2] += 24.0;
                if !self.point_solid(&spot) {
                    self.velocity = scaled(&forward, 50.0);
                    self.velocity[2] = 310.0;
                    self.waterjumptime = 2.0;
                    self.onground = false;
                    self.cmd.canjump = false;
                }
            }
        }

        let (f, s, u) = (self.cmd.forwardmove, self.cmd.sidemove, self.cmd.upmove);
        let mut wishdir = if f * f + s * s + u * u == 0.0 {
            [0.0, 0.0, -60.0] // sinks slowly
        } else {
            let (forward, _) = angles::forward_up(&self.cmd.viewangles);
            let right = angles::right(&self.cmd.viewangles);
            let up = [0.0f32, 0.0, 1.0];
            let wish = |i: usize| f * forward[i] + s * right[i] + u * up[i];
            [wish(0), wish(1), wish(2)]
        };
        let mut wishspeed = normalize_length(&mut wishdir);
        wishspeed = (minf(wishspeed, (*cl).movevars_maxspeed) as f64 * 0.7) as f32;
        if self.crouched {
            wishspeed = (wishspeed as f64 * 0.5) as f32;
        }

        if self.waterjumptime <= 0.0 {
            let frametime = self.cmd.frametime;
            let depth = if env.protocol() == PROTOCOL_QUAKEWORLD { self.waterlevel as f64 } else { 1.0 };
            let friction = (1.0 - frametime * (*cl).movevars_waterfriction as f64 * depth) as f32;
            self.velocity = scaled(&self.velocity, boundf(0.0, friction, 1.0));

            let addspeed = wishspeed - dot(&self.velocity, &wishdir);
            if addspeed > 0.0 {
                let accelspeed = mind((*cl).movevars_wateraccelerate as f64 * frametime * wishspeed as f64, addspeed as f64) as f32;
                self.velocity = ma(&self.velocity, accelspeed, &wishdir);
            }

            // the jump button swims up
            if self.cmd.jump {
                self.velocity[2] = if self.watertype & SUPERCONTENTS_LAVA != 0 {
                    50.0
                } else if self.watertype & SUPERCONTENTS_SLIME != 0 {
                    80.0
                } else if matches!(env.gamemode(), gamemode_t::GAME_NEXUIZ | gamemode_t::GAME_XONOTIC | gamemode_t::GAME_VORETOURNAMENT) {
                    200.0
                } else {
                    100.0
                };
            }
        }
        self.slide(cl);
    }

    /// CL_ClientMovement_Physics_CPM_PM_Aircontrol: turning in the air with only the forward key
    unsafe fn air_control(&mut self, cl: *const client_state_t, wishdir: &Vec3, wishspeed: f32) {
        let mut k = 32.0 * (2.0 * in_direction(self.cmd.forwardmove, self.cmd.sidemove, 0.0) - 1.0);
        if k <= 0.0 {
            return;
        }
        k *= boundf(0.0, wishspeed / (*cl).movevars_maxairspeed, 1.0);

        let zspeed = self.velocity[2];
        self.velocity[2] = 0.0;
        let mut speed = normalize_length(&mut self.velocity);
        let dot = dot(&self.velocity, wishdir);
        if dot > 0.0 {
            // no change of direction while slowing down
            k = (k as f64 * ((dot as f64).powf((*cl).movevars_aircontrol_power as f64) * self.cmd.frametime)) as f32;
            let sideways = (maxf(0.0, 1.0 - dot * dot) as f64).sqrt();
            speed = maxd(0.0, speed as f64 - (*cl).movevars_aircontrol_penalty as f64 * sideways * k as f64 / 32.0) as f32;
            k *= (*cl).movevars_aircontrol;
            let turned = |i: usize| speed * self.velocity[i] + k * wishdir[i];
            self.velocity = normalized(&[turned(0), turned(1), turned(2)]);
        }
        self.velocity = scaled(&self.velocity, speed);
        self.velocity[2] = zspeed;
    }

    /// CL_ClientMovement_Physics_PM_Accelerate
    fn accelerate(&mut self, moveflags: u32, wishdir: &Vec3, a: Accelerate) {
        let Accelerate { wishspeed, mut wishspeed0, accel, mut accelqw, stretchfactor, sidefric, speedlimit } = a;
        let frametime = self.cmd.frametime;
        let speedclamp = if stretchfactor > 0.0 {
            stretchfactor
        } else if accelqw < 0.0 {
            1.0
        } else {
            -1.0 // no clamping
        };
        if accelqw < 0.0 {
            accelqw = -accelqw;
        }
        if moveflags & Q2AIRACCELERATE != 0 {
            wishspeed0 = wishspeed; // without a bug of Quake 1
        }

        let mut straight = dot(&self.velocity, wishdir);
        let vel_z = self.velocity[2];
        let xy = [self.velocity[0], self.velocity[1], self.velocity[2] - vel_z];
        let mut perpend = ma(&xy, -straight, wishdir);
        let step = (accel as f64 * frametime * wishspeed0 as f64) as f32;

        let mut current = length(&xy);
        if speedlimit > 0.0 {
            accelqw = adjust_airaccel_qw(accelqw, (speedlimit - boundf(wishspeed, current, speedlimit)) / maxf(1.0, speedlimit - wishspeed));
        }
        let forward = current + boundf(0.0, wishspeed - current, step) * accelqw + step * (1.0 - accelqw);
        let mut backward = current - boundf(0.0, wishspeed + current, step) * accelqw - step * (1.0 - accelqw);
        if backward < 0.0 {
            backward = 0.0;
        }
        straight = straight + boundf(0.0, wishspeed - straight, step) * accelqw + step * (1.0 - accelqw);

        let perpend2 = dot(&perpend, &perpend);
        if sidefric < 0.0 && perpend2 != 0.0 {
            // only as much sideways friction as leaves the speed that braking would
            let f = maxd(0.0, 1.0 + frametime * wishspeed as f64 * sidefric as f64) as f32;
            let mut fmin = (backward * backward - straight * straight) / perpend2;
            if fmin <= 0.0 {
                perpend = scaled(&perpend, f);
            } else {
                fmin = (fmin as f64).sqrt() as f32;
                perpend = scaled(&perpend, maxf(fmin, f));
            }
        } else {
            // this scale stays a double
            let f = maxd(0.0, 1.0 - frametime * wishspeed as f64 * sidefric as f64);
            for v in &mut perpend {
                *v = (*v as f64 * f) as f32;
            }
        }
        self.velocity = ma(&perpend, straight, wishdir);

        if speedclamp >= 0.0 {
            let preclamp = length(&self.velocity);
            if preclamp > 0.0 {
                current += (forward - current) * speedclamp;
                if current < preclamp {
                    self.velocity = scaled(&self.velocity, current / preclamp);
                }
            }
        }
        self.velocity[2] += vel_z;
    }

    /// CL_ClientMovement_Physics_PM_AirAccelerate: Warsow's
    unsafe fn accelerate_warsow(&mut self, cl: *const client_state_t, wishdir: &Vec3, mut wishspeed: f32) {
        if wishspeed == 0.0 {
            return;
        }
        let cl = &*cl;
        let (maxairspeed, frametime) = (cl.movevars_maxairspeed, self.cmd.frametime);
        let current = [self.velocity[0], self.velocity[1], 0.0];
        let curspeed = length(&current);
        if wishspeed > curspeed * 1.01 {
            let faster = (curspeed as f64 + (cl.movevars_warsowbunny_airforwardaccel * maxairspeed) as f64 * frametime) as f32;
            if faster < wishspeed {
                wishspeed = faster;
            }
        } else {
            let topspeed = cl.movevars_warsowbunny_topspeed;
            let mut f = (topspeed - curspeed) / (topspeed - maxairspeed);
            if f < 0.0 {
                f = 0.0;
            }
            wishspeed = (maxf(curspeed, maxairspeed) as f64 + (cl.movevars_warsowbunny_accel * f * maxairspeed) as f64 * frametime) as f32;
        }
        let toward = |i: usize| wishdir[i] * wishspeed - current[i];
        let mut acceldir = [toward(0), toward(1), toward(2)];
        let addspeed = normalize_length(&mut acceldir);

        let mut accelspeed = ((cl.movevars_warsowbunny_turnaccel * maxairspeed) as f64 * frametime) as f32;
        if accelspeed > addspeed {
            accelspeed = addspeed;
        }
        let ratio = cl.movevars_warsowbunny_backtosideratio;
        if ratio < 1.0 {
            let direction = normalized(&current);
            let dot = dot(&acceldir, &direction);
            if dot < 0.0 {
                acceldir = ma(&acceldir, -(1.0 - ratio) * dot, &direction);
            }
        }
        self.velocity = ma(&self.velocity, accelspeed, &acceldir);
    }

    /// CL_ClientMovement_Physics_CheckJump: the button has to come up between jumps, unless the server doesn't care
    unsafe fn check_jump(&mut self, env: &Env) {
        if !self.cmd.jump {
            self.cmd.canjump = true;
        } else if self.onground && (self.cmd.canjump || env.cl_movement_track_canjump().integer == 0) {
            self.velocity[2] += (*env.client).movevars_jumpvelocity;
            self.onground = false;
            self.cmd.canjump = false;
        }
    }

    /// friction and acceleration on the ground
    unsafe fn ground_velocity(&mut self, env: &Env, wishdir: &Vec3, mut wishspeed: f32) {
        let cl = env.client;
        let frametime = self.cmd.frametime;
        wishspeed = minf(wishspeed, (*cl).movevars_maxspeed);
        if self.crouched {
            wishspeed = (wishspeed as f64 * 0.5) as f32;
        }

        let speed = ((self.velocity[0] * self.velocity[0] + self.velocity[1] * self.velocity[1]) as f64).sqrt() as f32;
        if speed > 0.0 {
            let mut friction = (*cl).movevars_friction;
            if (*cl).movevars_edgefriction != 1.0 {
                // more of it where there is no ground 16 units ahead (the start is at the feet even for the box, as in
                // QuakeWorld)
                let ahead = [
                    self.origin[0] + self.velocity[0] * (16.0 / speed),
                    self.origin[1] + self.velocity[1] * (16.0 / speed),
                    self.origin[2] + self.mins[2],
                ];
                let below = [ahead[0], ahead[1], ahead[2] - 34.0];
                let trace = self.trace_edge(&ahead, &below, env.protocol() == PROTOCOL_QUAKEWORLD);
                if trace.fraction == 1.0 && !trace.startsolid {
                    friction *= (*cl).movevars_edgefriction;
                }
            }
            let stopspeed = (*cl).movevars_stopspeed;
            let slow = if speed < stopspeed { stopspeed / speed } else { 1.0 };
            let keep = (1.0 - frametime * friction as f64 * slow as f64) as f32;
            self.velocity = scaled(&self.velocity, maxf(keep, 0.0));
        }

        let addspeed = wishspeed - dot(&self.velocity, wishdir);
        if addspeed > 0.0 {
            let accelspeed = mind((*cl).movevars_accelerate as f64 * frametime * wishspeed as f64, addspeed as f64) as f32;
            self.velocity = ma(&self.velocity, accelspeed, wishdir);
        }
    }

    /// acceleration in the air
    unsafe fn air_velocity(&mut self, cl: *const client_state_t, wishdir: &Vec3, wishspeed0: f32) {
        let v = &*cl;
        let (forwardmove, sidemove) = (self.cmd.forwardmove, self.cmd.sidemove);
        let mut accelqw = v.movevars_airaccel_qw;
        let mut wishspeed = minf(wishspeed0, v.movevars_maxairspeed);
        if self.crouched {
            wishspeed = (wishspeed as f64 * 0.5) as f32;
        }
        let mut accel = v.movevars_airaccelerate;
        let accelerating = dot(&self.velocity, wishdir) > 0.0;
        let wishspeed2 = wishspeed;

        // CPMA: stopping faster, and other settings for strafing (1 for only sideways keys)
        if v.movevars_airstopaccelerate != 0.0 {
            let direction = normalized(&[self.velocity[0], self.velocity[1], 0.0]);
            accel += (v.movevars_airstopaccelerate - accel) * maxf(0.0, -dot(&direction, wishdir));
        }
        let strafity = in_direction(forwardmove, sidemove, -90.0) + in_direction(forwardmove, sidemove, 90.0);
        if v.movevars_maxairstrafespeed != 0.0 {
            wishspeed = minf(wishspeed, geom_lerp(v.movevars_maxairspeed, strafity, v.movevars_maxairstrafespeed));
        }
        if v.movevars_airstrafeaccelerate != 0.0 {
            accel = geom_lerp(v.movevars_airaccelerate, strafity, v.movevars_airstrafeaccelerate);
        }
        if v.movevars_airstrafeaccel_qw != 0.0 {
            let nearer = if strafity as f64 > 0.5 { v.movevars_airstrafeaccel_qw } else { v.movevars_airaccel_qw };
            let rest = |qw: f32| (1.0 - (qw as f64).abs()) as f32;
            let lerped = 1.0 - geom_lerp(rest(v.movevars_airaccel_qw), strafity, rest(v.movevars_airstrafeaccel_qw));
            accelqw = if nearer >= 0.0 { lerped } else { -lerped };
        }

        if v.movevars_warsowbunny_turnaccel != 0.0 && accelerating && sidemove == 0.0 && forwardmove != 0.0 {
            self.accelerate_warsow(cl, wishdir, wishspeed2);
        } else {
            let a = Accelerate {
                wishspeed,
                wishspeed0,
                accel,
                accelqw,
                stretchfactor: v.movevars_airaccel_qw_stretchfactor,
                sidefric: v.movevars_airaccel_sideways_friction / v.movevars_maxairspeed,
                speedlimit: v.movevars_airspeedlimit_nonqw,
            };
            self.accelerate(v.moveflags, wishdir, a);
        }
        if v.movevars_aircontrol != 0.0 {
            self.air_control(cl, wishdir, wishspeed2);
        }
    }

    /// CL_ClientMovement_Physics_Walk: on the ground and in the air
    unsafe fn walk(&mut self, env: &Env) {
        let cl = env.client;
        self.check_jump(env);

        let (forward, right) = yaw_vectors(self.cmd.viewangles[YAW]);
        let wish = |i: usize| self.cmd.forwardmove * forward[i] + self.cmd.sidemove * right[i];
        let mut wishdir = [wish(0), wish(1), wish(2)];
        let wishspeed = normalize_length(&mut wishdir);

        let was_onground = self.onground;
        if was_onground {
            self.ground_velocity(env, &wishdir, wishspeed);
        } else if self.waterjumptime <= 0.0 {
            self.air_velocity(cl, &wishdir, wishspeed);
        }

        // gravity, in two halves around the move if the server wants it independent of the frame rate
        let moveflags = (*cl).moveflags;
        let gravity = (((*cl).movevars_gravity * (*cl).movevars_entgravity) as f64 * self.cmd.frametime) as f32;
        let halves = moveflags & GRAVITYUNAFFECTEDBYTICRATE != 0;
        let onground = moveflags & NOGRAVITYONGROUND == 0;
        if !was_onground || onground {
            self.velocity[2] -= if halves { gravity * 0.5 } else { gravity };
        }
        if was_onground {
            if env.protocol() == PROTOCOL_QUAKEWORLD {
                self.velocity[2] = 0.0;
            }
            if dot(&self.velocity, &self.velocity) != 0.0 {
                self.slide(cl);
            }
        } else {
            self.slide(cl);
        }
        if (onground || !self.onground) && halves {
            self.velocity[2] -= gravity * 0.5;
        }
    }

    /// CL_ClientMovement_PlayerMove
    unsafe fn player_move(&mut self, env: &Env) {
        if !self.cmd.jump {
            self.cmd.canjump = true;
        }
        self.waterjumptime = (self.waterjumptime as f64 - self.cmd.frametime) as f32;
        self.update_status(env.client);
        if self.waterlevel >= 2 {
            self.swim(env);
        } else {
            self.walk(env);
        }
    }

    /// CL_ClientMovement_PlayerMove_Frame: one move of the history. More than 50 ms are two moves, as in QuakeWorld.
    ///
    /// # Safety
    /// The engine's globals behind `env`, with a world to trace in.
    pub(super) unsafe fn frame(&mut self, env: &Env) {
        if self.cmd.frametime > 0.0005 {
            if self.cmd.frametime > 0.05 {
                self.cmd.frametime /= 2.0;
                self.player_move(env);
            }
            self.player_move(env);
        } else if !self.cmd.jump {
            // the server doesn't run this move, but sees the button
            self.cmd.canjump = true;
        }
    }
}
