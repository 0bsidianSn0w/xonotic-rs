// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/world.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.


//! The area grid (replaces the entity area checking of engine/world.c): which entities are near a box. Every trace
//! and touch check of the server and of the client's prediction asks it.
//!
//! A world is divided into 128x128 columns. Each has a list of the entities in it, and one more list holds the
//! entities that are too big or outside. The order of the lists decides the order of touches and which of two equal
//! hits wins, so they are the C's lists: new links go to the end, and a search reads the outside list first, then the
//! cells row by row.
//!
//! What differs is where things are in memory, not what happens:
//! - The C goes from a link to the edict (for `free`), to its private data (for the bounds) and back. Here a link knows
//!   how far it is from the bounds, which are right in front of the links; the edict is only read when the box
//!   overlaps, and the caller needs it then anyway.
//! - The cells' heads are only the two pointers (the C's also have an unused number). The space that saves holds one
//!   bit per cell that is set if there may be something in it, so a search over many cells skips the empty ones.
//! - An entity's links are used from the first on, so unlinking stops at the first unused one instead of reading all 16.
//!
//! - `cells`: the cells of a box
//! - `links`: the lists
//! - `search`: the entities in a box

pub mod cells;
pub mod links;
pub mod search;

use crate::sys::prvm_edict_t;
use crate::v4::V4;
use cells::{Cells, GRID};
use core::ffi::{c_char, c_int, c_void};
use core::mem::size_of;
use links::{Link, List};

/// ENTITYGRIDAREAS: an entity in more cells than this goes to the outside list
pub const MAX_LINKS: usize = 16;
const CELLS: usize = GRID as usize * GRID as usize;
const USED_WORDS: usize = GRID as usize / 64;

/// The part of edict_engineprivate_t that belongs to the area grid, from areamins on (world.c checks the layout).
#[repr(C)]
pub struct Area {
    mins: [f32; 3],
    /// so that four floats can be read from mins without touching maxs, which was written separately
    unused: f32,
    maxs: [f32; 3],
    /// number of the last search that saw this entity: it can be in several cells
    marker: c_int,
    links: [Link; MAX_LINKS],
}

/// world_t as an engine with XRS_RUST has it, up to what the grid needs (world.c checks the layout)
#[repr(C)]
pub struct World {
    filename: [c_char; 128],
    mins: [f32; 3],
    maxs: [f32; 3],
    pub(crate) prog: *mut c_void,
    stats_calls: c_int,
    stats_nodechecks: c_int,
    stats_entitychecks: c_int,
    cells: [List; CELLS],
    /// per row, a bit for each cell that may have something in it; searches clear those of empty cells
    used: [[u64; USED_WORDS]; GRID as usize],
    /// the size was set while something was linked, see `World::reset`
    stale: c_int,
    fill: [u8; CELLS * (size_of::<Link>() - size_of::<List>()) - size_of::<[[u64; USED_WORDS]; GRID as usize]>() - size_of::<c_int>()],
    outside: Link,
    bias: [f32; 3],
    scale: [f32; 3],
    grid_mins: [f32; 3],
    grid_maxs: [f32; 3],
    grid_size: [f32; 3],
    marker: c_int,
}

/// World_SetSize behind the copying of its arguments: the grid of a world whose mins and maxs are set, without entities.
/// # Safety
/// `world` is a valid world_t
#[no_mangle]
pub unsafe extern "C" fn xrs_world_setsize(world: *mut World, mingridsize: f32) {
    let w = &mut *world;
    // the marker is not allowed to be 0
    w.marker = w.marker.max(1);
    let n = GRID as f32;
    for i in 0..3 {
        // the world's box, or a larger one around the same center so that the grid isn't too fine
        let (min, max) = (w.mins[i], w.maxs[i]);
        let (size, least) = (max - min, n * mingridsize);
        let size = if size > least { size } else { least };
        w.grid_size[i] = size;
        w.grid_mins[i] = (min + max - size) * 0.5;
        w.grid_maxs[i] = (min + max + size) * 0.5;
        w.bias[i] = -w.grid_mins[i];
        w.scale[i] = n / size;
    }
    World::reset(world);
}

/// World_UnlinkEdict
/// # Safety
/// `area` belongs to an edict, everything it is linked to is valid
#[no_mangle]
pub unsafe extern "C" fn xrs_world_unlink(area: *mut Area) {
    for i in 0..MAX_LINKS {
        let link = &raw mut (*area).links[i];
        // the first links are used first
        if !links::is_linked(link) {
            break;
        }
        links::remove(link);
    }
}

/// World_UnlinkAll
/// # Safety
/// `world` and everything linked into it are valid
#[no_mangle]
pub unsafe extern "C" fn xrs_world_unlinkall(world: *mut World) {
    World::unlink_all(world)
}

/// World_LinkEdict for an entity that belongs into the grid: takes it out of the lists it is in, and adds it with its
/// new box.
/// # Safety
/// `world` is valid, `area` belongs to its edict `entitynumber`, `mins` and `maxs` are 3 floats each
#[no_mangle]
pub unsafe extern "C" fn xrs_world_link(world: *mut World, area: *mut Area, entitynumber: c_int, mins: *const f32, maxs: *const f32) {
    // read before writing: they may be the area's own
    let (mins, maxs) = (V4::load3(mins), V4::load3(maxs));
    xrs_world_unlink(area);
    mins.store((&raw mut (*area).mins).cast());
    maxs.store3((&raw mut (*area).maxs).cast());
    let cells = Cells::of_box(mins, maxs, &(*world).bias, &(*world).scale);
    World::link(world, area, entitynumber, &cells);
}

/// World_EntitiesInBox with a program: writes the first `maxlist` entities to `list` and returns how many there are,
/// or -1 if there is a link with an invalid entity number.
/// # Safety
/// `world` and everything linked into it are valid, `edicts` has `max_edicts`, `list` has room for `maxlist`
#[no_mangle]
pub unsafe extern "C" fn xrs_world_entitiesinbox(
    world: *mut World,
    mins: *const f32,
    maxs: *const f32,
    maxlist: c_int,
    list: *mut *mut prvm_edict_t,
    edicts: *mut prvm_edict_t,
    max_edicts: c_int,
) -> c_int {
    World::search(world, V4::load3(mins), V4::load3(maxs), search::Found::new(list, maxlist, edicts, max_edicts))
}
