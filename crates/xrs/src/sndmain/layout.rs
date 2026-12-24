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

//! S_SetChannelLayout: the speakers' order and directions.

use super::{Listener, Printf, SpeakerLayout, LISTENERS};
use core::ffi::{c_int, c_uint};

/// SND_CHANNELLAYOUT_*
const AUTO: c_int = 0;
const STANDARD: c_int = 1;
const ALSA: c_int = 2;

const fn l(channel_unswapped: c_int, yawangle: f32, dotscale: f32, dotbias: f32, ambientvolume: f32) -> Listener {
    Listener { channel_unswapped, yawangle, dotscale, dotbias, ambientvolume }
}
const NONE: Listener = l(0, 0.0, 0.0, 0.0, 0.0);
/// we don't have any good lfe sound sources and it would take some filtering work to generate them (and they'd
/// probably still be wrong), so...  no lfe
const LFE: Listener = l(5, 0.0, 0.0, 0.0, 0.0);

/// Our speaker layouts are based on ALSA. They differ from those Win32 and Mac OS X APIs use when there's more than
/// 4 channels. (rear left + rear right, and front center + LFE are swapped).
const LAYOUTS: [SpeakerLayout; 5] = [
    SpeakerLayout {
        name: c"surround71".as_ptr(),
        channels: 8,
        listeners: [
            l(0, 45.0, 0.2, 0.2, 0.5),  // front left
            l(1, 315.0, 0.2, 0.2, 0.5), // front right
            l(2, 135.0, 0.2, 0.2, 0.5), // rear left
            l(3, 225.0, 0.2, 0.2, 0.5), // rear right
            l(4, 0.0, 0.2, 0.2, 0.5),   // front center
            LFE,
            l(6, 90.0, 0.2, 0.2, 0.5),  // side left
            l(7, 180.0, 0.2, 0.2, 0.5), // side right
        ],
    },
    SpeakerLayout {
        name: c"surround51".as_ptr(),
        channels: 6,
        listeners: [
            l(0, 45.0, 0.2, 0.2, 0.5),  // front left
            l(1, 315.0, 0.2, 0.2, 0.5), // front right
            l(2, 135.0, 0.2, 0.2, 0.5), // rear left
            l(3, 225.0, 0.2, 0.2, 0.5), // rear right
            l(4, 0.0, 0.2, 0.2, 0.5),   // front center
            LFE,
            NONE,
            NONE,
        ],
    },
    // these systems sometimes have a subwoofer as well, but it has no channel of its own
    SpeakerLayout {
        name: c"surround40".as_ptr(),
        channels: 4,
        listeners: [
            l(0, 45.0, 0.3, 0.3, 0.8),  // front left
            l(1, 315.0, 0.3, 0.3, 0.8), // front right
            l(2, 135.0, 0.3, 0.3, 0.8), // rear left
            l(3, 225.0, 0.3, 0.3, 0.8), // rear right
            NONE,
            NONE,
            NONE,
            NONE,
        ],
    },
    SpeakerLayout {
        name: c"stereo".as_ptr(),
        channels: 2,
        listeners: [
            l(0, 90.0, 0.5, 0.5, 1.0),  // side left
            l(1, 270.0, 0.5, 0.5, 1.0), // side right
            NONE,
            NONE,
            NONE,
            NONE,
            NONE,
            NONE,
        ],
    },
    SpeakerLayout { name: c"mono".as_ptr(), channels: 1, listeners: [l(0, 0.0, 0.0, 1.0, 1.0), NONE, NONE, NONE, NONE, NONE, NONE, NONE] },
];

/// swaps the left and right speakers
fn swap_sides(speakers: &mut [Listener; LISTENERS], channels: c_uint) {
    if channels == 8 {
        speakers.swap(6, 7);
    }
    if matches!(channels, 4 | 6 | 8) {
        speakers.swap(2, 3);
    }
    if matches!(channels, 2 | 4 | 6 | 8) {
        speakers.swap(0, 1);
    }
}

/// S_SetChannelLayout: fills `out` for a number of output channels. `wanted` is the cvar snd_channellayout,
/// `set_wanted` changes it and returns what it is then, `used` is the layout used so far. Returns the one to use.
///
/// # Safety
/// `out` valid, the functions as snd_main.c passes them
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_set_layout(out: *mut SpeakerLayout, channels: u16, swap: bool, mut wanted: c_int, used: c_int, set_wanted: unsafe extern "C" fn(c_int) -> c_int, printf: Printf) -> c_int {
    let mut speakers = match LAYOUTS.iter().find(|l| l.channels == channels as c_uint) {
        Some(l) => *l,
        None => {
            printf(c"S_SetChannelLayout: can't find the speaker layout for %hu channels. Defaulting to mono output\n".as_ptr(), channels as c_int);
            LAYOUTS[LAYOUTS.len() - 1]
        }
    };
    // Swap the left and right channels if snd_swapstereo is set
    if swap {
        swap_sides(&mut speakers.listeners, speakers.channels);
    }

    // Sanity check
    if !(AUTO..=ALSA).contains(&wanted) {
        wanted = set_wanted(STANDARD);
    }
    let layout = if wanted != AUTO {
        wanted
    } else if used == AUTO {
        // we're in the sound engine initialization
        set_wanted(STANDARD);
        STANDARD
    } else {
        used
    };

    // Convert our layout (= ALSA) to the standard layout if necessary
    if matches!(speakers.channels, 6 | 8) {
        if layout == STANDARD {
            speakers.listeners.swap(2, 4);
            speakers.listeners.swap(3, 5);
        }
        printf(c"S_SetChannelLayout: using %s speaker layout for 3D sound\n".as_ptr(), if layout == ALSA { c"ALSA" } else { c"standard" }.as_ptr());
    }
    *out = speakers;
    layout
}
