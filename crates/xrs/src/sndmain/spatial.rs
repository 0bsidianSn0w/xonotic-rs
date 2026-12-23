// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/snd_main.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! SND_Spatialize: the volume of a channel at each speaker, from the cvars, the distance and the direction.

use super::{Channel, Listener, Sfx, Sound, FLAG_FULLVOLUME, LISTENERS, MAX_EDICTS};
use crate::matrix::Matrix4x4;
use crate::v4::{ilength2, V4};
use core::f64::consts::{FRAC_1_SQRT_2, PI};
use core::ffi::c_int;
use core::mem::{offset_of, size_of};

pub const METHOD_NONE: c_int = 0;
pub const METHOD_LOG: c_int = 1;
pub const METHOD_POW: c_int = 2;
pub const METHOD_THRESH: c_int = 3;

/// xrs_snd_spatial_t of snd_main.c: what stays the same for all channels of a frame
#[repr(C)]
pub struct Spatial {
    pub power: f32,
    pub min: f32,
    pub diff: f32,
    pub offset: f32,
    pub factor: f32,
    /// spatialmethod_t
    pub method: c_int,
    /// Speakers 4 to 7 are silent (as with up to four speakers) and the matrices have ordinary values, so the volume
    /// there is 0 without calculating it.
    pub upper_silent: c_int,
    pub unused: c_int,
    /// listener_basematrix
    pub base: Matrix4x4,
    /// turns the listener's view towards each speaker (set with the layout)
    pub rotate: [Matrix4x4; LISTENERS],
    /// the first three rows of listener_matrix, four speakers side by side: [half][row][column][speaker]
    pub matrix: [[[[f32; 4]; 4]; 3]; LISTENERS / 4],
}

const _: () = assert!(size_of::<Spatial>() == 992 && offset_of!(Spatial, rotate) == 96 && offset_of!(Spatial, matrix) == 608);

/// values the shortcut for silent speakers is safe with: far from where a square or a sum could overflow
const ORDINARY: f32 = 1e8;

/// the spatialization settings, from cvars
#[repr(C)]
pub struct Settings {
    pub min: f32,
    pub max: f32,
    pub control: f32,
    pub power: f32,
    pub min_radius: f32,
    pub max_radius: f32,
}

// C's min and max: with a NaN they give the second value
#[inline(always)]
pub(super) fn cmin(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}
#[inline(always)]
pub(super) fn cmax(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}
/// C's bound(0, x, 1): 0 for a NaN
#[inline(always)]
fn bound01(x: f64) -> f64 {
    if x >= 0.0 {
        if x < 1.0 { x } else { 1.0 }
    } else {
        0.0
    }
}

/// VectorNormalize
#[inline(always)]
fn normalize(v: [f32; 3]) -> [f32; 3] {
    let i = ilength2(v[0] * v[0] + v[1] * v[1] + v[2] * v[2], 0.0).0;
    [v[0] * i, v[1] * i, v[2] * i]
}

impl Spatial {
    /// The settings part of S_Update. As in the C, values a method doesn't set keep what they had: METHOD_THRESH
    /// compares with the offset of an earlier setting.
    pub fn set_up(&mut self, c: &Settings) {
        self.min = c.min;
        self.diff = c.max - self.min;
        if c.control == 0.0 {
            self.method = METHOD_NONE;
            return;
        }
        self.power = c.power;
        let near;
        let far;
        if self.power == 0.0 {
            self.method = METHOD_LOG;
            near = (cmax(1.0, c.min_radius) as f64).ln();
            far = (cmax(1.0, c.max_radius) as f64).ln();
        } else {
            self.method = METHOD_POW;
            near = (c.min_radius as f64).powf(self.power as f64);
            far = (c.max_radius as f64).powf(self.power as f64);
        }
        if near - far == 0.0 {
            self.method = METHOD_THRESH;
        } else {
            self.offset = near as f32;
            self.factor = (1.0 / (far - near)) as f32;
        }
    }

    /// The listener's matrix for each speaker: Matrix4x4_Concat of `rotate` and `base`.
    pub fn set_listener(&mut self, speakers: &[Listener; LISTENERS]) {
        let base = self.base.m.map(V4::new);
        let mut largest = 0.0f32;
        let mut rows = [[0.0; 4]; 3];
        for (i, r) in self.rotate.iter().enumerate() {
            // unused speakers all look the same way
            if i == 0 || speakers[i].yawangle != speakers[i - 1].yawangle {
                rows = core::array::from_fn(|y| {
                    let r = &r.m[y];
                    (V4::splat(r[0]) * base[0] + V4::splat(r[1]) * base[1] + V4::splat(r[2]) * base[2] + V4::splat(r[3]) * base[3]).array()
                });
            }
            for y in 0..3 {
                for x in 0..4 {
                    let v = rows[y][x];
                    self.matrix[i / 4][y][x][i % 4] = v;
                    // a NaN counts as too large
                    largest = if v.abs() <= largest { largest } else if v.is_nan() { f32::INFINITY } else { v.abs() };
                }
            }
        }
        self.upper_silent = (largest < ORDINARY && speakers[4..].iter().all(|l| l.dotscale == 0.0 && l.dotbias == 0.0)) as c_int;
    }

    /// how much the direction counts at this distance: the factor of the direction vector, if there is one
    #[inline]
    fn separation(&self, dist: f32) -> Option<f64> {
        let (min, diff) = (self.min, self.diff);
        match self.method {
            METHOD_LOG if dist == 0.0 => Some((min + diff * (self.factor < 0.0) as u8 as f32) as f64), // avoid log(0), but do the right thing
            METHOD_LOG => Some(min as f64 + diff as f64 * bound01(((dist as f64).ln() - self.offset as f64) * self.factor as f64)),
            METHOD_POW => Some(min as f64 + diff as f64 * bound01(((dist as f64).powf(self.power as f64) - self.offset as f64) * self.factor as f64)),
            METHOD_THRESH => Some((min + diff * (dist < self.offset) as u8 as f32) as f64),
            _ => None,
        }
    }

    /// Volumes from the direction. For each speaker the origin is turned into its view and normalized; how far it is
    /// to the front gives the volume. Four speakers at once.
    #[inline]
    fn speakers(&self, speakers: &[Listener; LISTENERS], origin: [f32; 3], dist: f32, intensity: f32) -> [f32; LISTENERS] {
        let scale = self.separation(dist);
        let mut volume = [0.0; LISTENERS];
        let o = origin.map(V4::splat);
        let upper = self.upper_silent == 0 || scale.is_some() || !(intensity < f32::INFINITY) || !origin.iter().all(|x| x.abs() < ORDINARY);
        for half in 0..1 + upper as usize {
            let m = &self.matrix[half];
            // SAFETY: loads of [f32; 4]
            let row = |y: usize| unsafe { o[0] * V4::load(m[y][0].as_ptr()) + o[1] * V4::load(m[y][1].as_ptr()) + o[2] * V4::load(m[y][2].as_ptr()) + V4::load(m[y][3].as_ptr()) };
            let (x, y, z) = (row(0), row(1), row(2));
            let d = (x * x + y * y + z * z).array();
            let (a, b) = (ilength2(d[0], d[1]), ilength2(d[2], d[3]));
            let mut front = (x * V4::new([a.0, a.1, b.0, b.1])).array();
            if let Some(f) = scale {
                front = front.map(|x| (x as f64 * f) as f32);
            }
            let l = &speakers[half * 4..half * 4 + 4];
            for i in 0..4 {
                volume[half * 4 + i] = intensity * cmax(0.0, front[i] * l[i].dotscale + l[i].dotbias);
            }
        }
        volume
    }

    /// Dolby Pro Logic: two channels, where a sound from behind has the right one inverted (prologic_invert).
    fn prologic(&self, frontangle: f32, origin: &[f32; 3], dist: f32, intensity: f32) -> ([f32; LISTENERS], c_int) {
        let mut invert = 1;
        let factor;
        if dist == 0.0 {
            factor = 0.5;
        } else {
            let mut v = normalize(self.base.transform(origin));
            if let Some(f) = self.separation(dist) {
                v = v.map(|x| (x as f64 * f) as f32);
            }
            // the z axis needs to be removed and normalized because otherwise the volume would get lower as the sound
            // source goes higher or lower then normal
            v[2] = 0.0;
            v = normalize(v);
            let side = ((v[0] as f64).acos() / PI * 180.0) as f32; // angle between 0 and 180 degrees
            let front = ((v[1] as f64).asin() / PI * 180.0) as f32; // angle between -90 and 90 degrees
            if side > frontangle {
                // this will cause the right channel to do a 180 degrees phase shift (turning the sound wave upside
                // down), but the best would be 90 degrees phase shift left and a -90 degrees phase shift right.
                invert = -1;
                // from the front left, to all the surround speakers (amount may vary, 1 in prologic I, 2 in prologic
                // II and 3 or 4 in prologic IIx), to the front right speaker
                let f = (side - frontangle) / (360.0 - 2.0 * frontangle);
                factor = if front > 0.0 { 1.0 - f } else { f };
            } else {
                // from the front left to the center to the front right speaker
                factor = ((front / frontangle) as f64 / 2.0 + 0.5) as f32;
            }
        }
        let mut volume = [0.0; LISTENERS];
        volume[0] = (intensity as f64 * (factor as f64).sqrt()) as f32;
        volume[1] = (intensity as f64 * ((1.0 - factor) as f64).sqrt()) as f32;
        (volume, invert)
    }
}

/// the same volume from everywhere (ambient sounds, the player's own, ATTN_NONE); `volume` for each speaker is
/// `level` times the speaker's own
#[inline]
pub(super) fn everywhere(speakers: &[Listener; LISTENERS], prologic: bool, level: f32) -> [f32; LISTENERS] {
    if prologic {
        let mut v = [0.0; LISTENERS];
        for i in 0..2 {
            v[i] = ((level * speakers[i].ambientvolume) as f64 * FRAC_1_SQRT_2) as f32;
        }
        v
    } else {
        core::array::from_fn(|i| level * speakers[i].ambientvolume)
    }
}

impl Sound {
    /// the volume of a channel before distance and direction
    ///
    /// # Safety
    /// `ch` valid, `sfx` valid or null
    #[inline]
    unsafe fn base_volume(&self, ch: *const Channel, isstatic: bool, sfx: *const Sfx) -> f32 {
        let mut vol = (*ch).basevolume;
        let own = (*ch).flags & FLAG_FULLVOLUME != 0;
        if isstatic {
            vol *= self.staticvolume;
        } else if !own {
            let (entnum, entchannel) = ((*ch).entnum, (*ch).entchannel);
            let kind = match entnum {
                MAX_EDICTS.. => 0,
                0 => 1,
                1.. if entnum <= self.maxclients => 2,
                _ => 3,
            };
            if let 0..=7 = entchannel {
                vol *= *self.volumes[kind][entchannel as usize];
                vol *= *self.volumes[4][entchannel as usize];
            } else {
                vol *= (self.channel_volume)(entchannel);
            }
        }
        // channels with FULLVOLUME manage their own volume (like CD tracks)
        if !own {
            vol *= self.volume;
        }

        let max = self.maxchannelvolume;
        if max > 0.0 {
            // clamp here to allow to go at most 10dB past mastervolume (before clamping), when mastervolume < -10dB
            // (so relative volumes don't get too messy)
            let most = 10.0 * max;
            vol = if vol >= 0.0 { if vol < most { vol } else { most } } else { 0.0 };
        }
        // always apply "master"
        vol *= self.mastervolume;

        // add in ReplayGain very late; prevent clipping when close
        if !sfx.is_null() && (*sfx).volume_peak > 0.0 {
            let peak = (*sfx).volume_peak;
            vol *= (*sfx).volume_mult;
            if max > 0.0 && vol * peak > max {
                vol = max / peak;
            }
        }
        if max > 0.0 {
            // clamp here to keep relative volumes of the channels correct
            vol = cmin(vol, max);
        }
        cmax(0.0, vol)
    }

    /// SND_Spatialize_WithSfx, but returns the volumes instead of storing them
    ///
    /// # Safety
    /// `ch` valid and only changed by this thread (apart from what the mixer changes), `sfx` valid or null, the
    /// pointers of `self` valid
    #[inline]
    pub(super) unsafe fn volumes_of(&self, ch: *mut Channel, isstatic: bool, sfx: *const Sfx) -> [f32; LISTENERS] {
        // update sound origin if we know about the entity
        if self.follows && (*ch).entnum > 0 {
            (self.follow)(ch);
        }
        let vol = self.base_volume(ch, isstatic, sfx);
        // TODO: implement doppler based on origin change relative to viewer and time of recent origin changes
        (*ch).mixspeed = (*ch).basespeed;

        let speakers = &(*self.layout).listeners;
        // anything coming from the view entity will always be full volume
        // LadyHavoc: make sounds with ATTN_NONE have no spatialization
        if self.is_view((*ch).entnum) || (*ch).distfade == 0.0 {
            (*ch).prologic_invert = 1;
            return everywhere(speakers, self.prologic != 0, vol);
        }

        // calculate stereo seperation and distance attenuation
        let origin = (*ch).origin;
        let l = &*self.listener_origin;
        let d = [l[0] - origin[0], l[1] - origin[1], l[2] - origin[2]];
        let dist = ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) as f64).sqrt() as f32;
        let f = (dist * (*ch).distfade) as f64;
        let (exponent, decibel) = (self.attenuation_exponent, self.attenuation_decibel);
        // most sounds of a map are out of reach: pow(0, exponent) is 0
        if f >= 1.0 && exponent > 0.0 && decibel == 0.0 && vol < f32::INFINITY {
            return [0.0; LISTENERS];
        }
        let near = if exponent == 0.0 { 1.0 } else { (1.0 - if 1.0 < f { 1.0 } else { f }).powf(exponent as f64) };
        let quiet = if decibel == 0.0 { 1.0 } else { 0.1f64.powf(0.1 * decibel as f64 * f) };
        let mut intensity = (vol as f64 * (near * quiet)) as f32;
        // also for a NaN
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        if !(intensity > 0.0) {
            return [0.0; LISTENERS];
        }
        if self.occlusion != 0 && (self.occluded)(&raw const (*ch).origin as *const f32) {
            intensity *= 0.5;
        }
        let spatial = &*self.spatial;
        if self.prologic != 0 {
            let (volume, invert) = spatial.prologic(self.frontangle, &origin, dist, intensity);
            (*ch).prologic_invert = invert;
            volume
        } else {
            (*ch).prologic_invert = 1;
            spatial.speakers(speakers, origin, dist, intensity)
        }
    }

    /// SND_Spatialize_WithSfx
    ///
    /// # Safety
    /// as `volumes_of`
    pub(super) unsafe fn spatialize(&self, ch: *mut Channel, isstatic: bool, sfx: *const Sfx) {
        let volume = self.volumes_of(ch, isstatic, sfx);
        (*ch).volume = volume;
    }
}

/// The spatialization settings of S_Update.
///
/// # Safety
/// valid pointers
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_spatial_settings(spatial: *mut Spatial, settings: *const Settings) {
    (*spatial).set_up(&*settings);
}

/// The matrices of S_Update, from `base` and `rotate` of `spatial`.
///
/// # Safety
/// valid pointers
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_listener(spatial: *mut Spatial, layout: *const super::SpeakerLayout) {
    (*spatial).set_listener(&(*layout).listeners);
}
