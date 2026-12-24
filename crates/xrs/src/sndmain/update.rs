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

//! S_Update: new volumes for all channels, once per frame.

use super::spatial::everywhere;
use super::{Channel, Sfx, Sound, AMBIENTS, LISTENERS, STATICS};
use core::ffi::{c_int, c_uint};

/// how many different static sounds to remember the first channel of; a map has a few
const KNOWN: usize = 64;

/// Finds the first static channel with a given sound. The C searches the channels from the start each time; this
/// remembers what it has seen on the way.
struct Firsts {
    sfx: [*const Sfx; KNOWN],
    channel: [u32; KNOWN],
    len: usize,
    /// channels before this one have been looked at
    seen: usize,
}

impl Firsts {
    /// the first channel from STATICS to `end` that has this `sfx`
    unsafe fn get(&mut self, channels: *const Channel, end: usize, sfx: *const Sfx) -> Option<usize> {
        if let Some(k) = self.sfx[..self.len].iter().position(|&s| s == sfx) {
            return Some(self.channel[k] as usize);
        }
        while self.seen < end {
            let i = self.seen;
            let s = Sound::sfx(channels.add(i)) as *const Sfx;
            if self.len == KNOWN {
                // no space to remember more: search from here, like the C
                return (i..end).find(|&j| Sound::sfx(channels.add(j)) as *const Sfx == sfx);
            }
            self.seen += 1;
            if !s.is_null() && !self.sfx[..self.len].contains(&s) {
                self.sfx[self.len] = s;
                self.channel[self.len] = i as u32;
                self.len += 1;
                if s == sfx {
                    return Some(i);
                }
            }
        }
        None
    }
}

#[inline(always)]
fn audible(volume: &[f32; LISTENERS]) -> bool {
    volume.iter().fold(false, |a, &v| a | (v != 0.0))
}

impl Sound {
    /// New volumes for the dynamic and static channels. Static channels with the same sound are combined into the
    /// first of them, so we don't mix five torches every frame. Returns the number of channels with a sound and of
    /// those that are heard.
    unsafe fn update(&self) -> (c_uint, c_uint) {
        let (mut total, mut mixed) = (0, 0);

        // only channels where a sound was started: the others needn't be read at all
        for w in 0..super::PLAYING_WORDS {
            let mut bits = (*self.playing)[w];
            while bits != 0 {
                let bit = bits & bits.wrapping_neg();
                let ch = self.channels.add(AMBIENTS + w * 64 + bits.trailing_zeros() as usize);
                bits ^= bit;
                let sfx = Sound::sfx(ch);
                if sfx.is_null() {
                    (*self.playing)[w] &= !bit;
                    continue;
                }
                total += 1;
                let volume = self.volumes_of(ch, false, sfx);
                (*ch).volume = volume;
                mixed += audible(&volume) as c_uint;
            }
        }

        let mut firsts = Firsts { sfx: [core::ptr::null(); KNOWN], channel: [0; KNOWN], len: 0, seen: STATICS };
        for i in STATICS..*self.total_channels as usize {
            let ch = self.channels.add(i);
            let sfx = Sound::sfx(ch);
            if sfx.is_null() {
                continue;
            }
            total += 1;
            let mut volume = self.volumes_of(ch, true, sfx);
            // no need to merge silent channels
            if audible(&volume) {
                match firsts.get(self.channels, i, sfx) {
                    Some(j) => {
                        let combined = &raw mut (*self.channels.add(j)).volume;
                        let sum: [f32; LISTENERS] = core::array::from_fn(|k| (*combined)[k] + volume[k]);
                        *combined = sum;
                        volume = [0.0; LISTENERS];
                    }
                    None => mixed += 1,
                }
            }
            (*ch).volume = volume;
        }
        (total, mixed)
    }
}

/// Values for S_UpdateAmbientSounds
#[repr(C)]
pub struct Ambient {
    /// how loud each should be here, from the map
    pub levels: [u8; AMBIENTS],
    /// cvars ambient_fade and ambient_level
    pub fade: f32,
    pub level: f32,
    /// cl.time - cl.oldtime
    pub time: f64,
}

/// S_UpdateAmbientSounds: fades the ambient channels towards their level.
///
/// # Safety
/// `s` as snd_main.c sets it up, `a` valid
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_update_ambient(s: *const Sound, a: *const Ambient) {
    let (s, a) = (&*s, &*a);
    let time = if 0.0 > a.time { 0.0 } else { a.time };
    let fade = time as f32 * a.fade / 256.0;
    for i in 0..AMBIENTS {
        let ch = s.channels.add(i);
        let sfx = Sound::sfx(ch);
        if sfx.is_null() || (*sfx).fetcher.is_null() {
            continue;
        }
        let level = if a.levels[i] < 8 { 0 } else { a.levels[i] };
        let vol = level as f32 * (1.0 / 256.0);
        // Don't adjust volume too fast
        let mut base = (*ch).basevolume;
        if base < vol {
            base += fade;
            if base > vol {
                base = vol;
            }
        } else if base > vol {
            base -= fade;
            if base < vol {
                base = vol;
            }
        }
        (*ch).basevolume = base;
        (*ch).volume = everywhere(&(*s.layout).listeners, s.prologic != 0, base * a.level * s.volume * s.mastervolume);
    }
}

/// The channel loop of S_Update; the counts are for cls.soundstats.
///
/// # Safety
/// `s` as snd_main.c sets it up; only the mixer uses the channels meanwhile
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_update_channels(s: *const Sound, totalsounds: *mut c_int, mixedsounds: *mut c_int) {
    let (total, mixed) = (*s).update();
    *totalsounds = total as c_int;
    *mixedsounds = mixed as c_int;
}
