// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2003-2006 Mathieu Olivier
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/fs.c and engine/filematch.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The file system's pure parts (replaces engine/fs.c's archive loading, file lookup, FS_Search, reading and path
//! functions, and engine/filematch.c). pk3 files come from servers, so everything read from one goes through
//! bounds-checked slices.
//!
//! What decides the results is the C's: which archive and which of several equal names wins, the order of search
//! results, how much a read returns and what the qfile_t holds afterwards. What is faster:
//! - an archive's directory is sorted once instead of inserting each file with a memmove of all that follow;
//! - each archive has a hash table behind its file list, so looking a name up costs one cache miss per archive
//!   that doesn't have it, not a binary search with a strcasecmp per step;
//! - FS_Search only looks at the files that start with the pattern's fixed part;
//! - wildcard matching takes linear, not exponential, steps per `*`.
//!
//! - FS_LoadFile inflates a file in one go, not 2 KB at a time;
//! - FS_Inflate doesn't copy everything it has for each 2 KB more.
//!
//! In fs.c stay: system calls, zlib and directory listing (they differ between systems), reached through the callbacks
//! in `types` and `engine`; the start of the file system (command line, the user's directory); FS_Rescan and
//! FS_ChangeGameDirs, which are mostly calls to the client and server; FS_Printf, for its arguments; and FS_Tell,
//! FS_UnGetc, FS_FileSize and FS_Purge, a line each, inlined by gcc.

/// loading pk3 and pak directories
pub mod archive;
/// path, dir, ls, which
pub mod commands;
/// FS_Deflate, FS_Inflate
pub mod deflate;
/// what this uses of the engine
pub mod engine;
/// game directories
pub mod gamedirs;
/// FS_LoadFile
pub mod load;
/// the sorted file list of an archive, its hash table, FS_FindFile
pub mod lookup;
/// opening and closing files
pub mod open;
/// path checks, extensions
pub mod path;
/// wildcards
pub mod pattern;
/// FS_Read, FS_Getc, FS_Seek
pub mod read;
/// FS_Search
pub mod search;
/// the list of directories and archives
pub mod searchpath;
/// stringlist_t and case-insensitive sorting
pub mod strlist;
/// mirrors of the C structs, engine callbacks
pub mod types;
/// FS_Write, FS_WriteFile, FS_CreatePath
pub mod write;
