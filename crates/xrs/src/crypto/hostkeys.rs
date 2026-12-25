// Copyright (C) 2010-2015 Rudolf Polzer (divVerent)
// Copyright (C) 2010-2020 Ashley Rose Hale (LadyHavoc)
// Copyright (C) 2010-2026 DarkPlaces contributors
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/crypto.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The keys of servers, as far as they were told by the servers' info replies or proved in a handshake. A server whose
//! key is known has to prove that it still has it.

use super::engine::*;
use crate::msg::crc::crc_block;
use crate::netchan::address::Address;
use crate::netchan::state::address_text;
use crate::netchan::text::{strlcpy, until_nul};
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_int};

/// CRYPTO_HOSTKEY_HASHSIZE
const HASH: usize = 8192;

/// crypto_storedhostkey_t
pub struct HostKey {
    next: Link,
    address: Address,
    /// which of our keys signed the server's ID
    pub key: c_int,
    /// the server's ID
    pub idfp: Fingerprint,
    pub aeslevel: c_int,
    pub issigned: bool,
}

type Link = Option<Box<HostKey>>;

struct Table(UnsafeCell<[Link; HASH]>);

// SAFETY: only the main thread connects and asks servers, as in the C
unsafe impl Sync for Table {}

static TABLE: Table = Table(UnsafeCell::new([const { None }; HASH]));

/// where the key of the server with this address is, or would be
unsafe fn entry(address: &Address, text: &[u8; 128]) -> (&'static mut Link, bool) {
    let mut link = &mut (*TABLE.0.get())[crc_block(until_nul(text)) as usize % HASH];
    while link.as_ref().is_some_and(|k| !k.address.same(address)) {
        link = &mut link.as_mut().unwrap().next;
    }
    let found = link.is_some();
    (link, found)
}

/// The key of the server with this address.
pub unsafe fn find(address: &Address) -> Option<&'static HostKey> {
    entry(address, &address_text(address)).0.as_deref()
}

/// Crypto_StoreHostKey: `keys` is "aeslevel id@key id@key ...", with a ~ before a key that didn't sign the ID. The
/// first ID for one of our keys counts. A known server can't change its key, but its encryption level can rise.
pub unsafe fn store(address: &Address, keys: &[u8], complain: bool) {
    let g = globals();
    let keys = until_nul(keys);
    // the level is one character
    let Some(&first) = keys.first() else { return };
    let aeslevel = (first as c_char as c_int - b'0' as c_int).clamp(0, 3);
    let mut rest = &keys[keys.iter().position(|&c| c == b' ').unwrap_or(keys.len())..];

    // (our key, ID, signed)
    let mut chosen = None;
    while chosen.is_none() && !rest.is_empty() {
        rest = &rest[1..];
        // (a space instead of the @ is fine too)
        let Some(end) = rest.iter().position(|&c| matches!(c, b' ' | b'@')) else { break };
        let (id, key) = (&rest[..end], &rest[end + 1..]);
        let (key, next) = key.split_at(key.iter().position(|&c| c == b' ').unwrap_or(key.len()));
        rest = next;
        let (key, issigned) = key.strip_prefix(b"~").map_or((key, true), |key| (key, false));
        let (Ok(id), Ok(key)) = (<&[u8; 44]>::try_from(id), <&[u8; 44]>::try_from(key)) else { continue };
        chosen = (0..KEYS).rev().find(|&i| !g.key(i).is_null() && g.fingerprint(i)[..44] == key[..]).map(|i| (i as c_int, id, issigned));
    }
    let Some((key, id, issigned)) = chosen else { return };
    let mut idfp = [0; 45];
    idfp[..44].copy_from_slice(id);

    let text = address_text(address);
    let (link, _) = entry(address, &text);
    if let Some(known) = link {
        let text = text.as_ptr();
        if complain {
            if known.key != key || known.idfp != idfp {
                Con_Printf(c"Server %s tried to change the host key to a value not in the host cache. Connecting to it will fail. To accept the new host key, do crypto_hostkey_clear %s\n".as_ptr(), text, text);
            }
            if known.aeslevel > aeslevel {
                Con_Printf(c"Server %s tried to reduce encryption status, not accepted. Connecting to it will fail. To accept, do crypto_hostkey_clear %s\n".as_ptr(), text, text);
            }
            if known.issigned && !issigned {
                Con_Printf(c"Server %s tried to reduce signature status, not accepted. Connecting to it will fail. To accept, do crypto_hostkey_clear %s\n".as_ptr(), text, text);
            }
        }
        known.aeslevel = known.aeslevel.max(aeslevel);
        known.issigned = issigned;
        return;
    }
    let first = &mut (*TABLE.0.get())[crc_block(until_nul(&text)) as usize % HASH];
    let next = first.take();
    *first = Some(Box::new(HostKey { next, address: *address, key, idfp, aeslevel, issigned }));
}

/// Crypto_ClearHostKey: whether there was one
///
/// # Safety
/// Called by the main thread only, as are the others.
#[no_mangle]
pub unsafe extern "C" fn xrs_crypto_hostkey_clear(address: &Address) -> bool {
    let (link, found) = entry(address, &address_text(address));
    if let Some(mut key) = link.take() {
        *link = key.next.take();
    }
    found
}

/// Crypto_ClearHostKeys
///
/// # Safety
/// Nobody uses a key of the table.
#[no_mangle]
pub unsafe extern "C" fn xrs_crypto_hostkeys_clear() {
    for link in &mut *TABLE.0.get() {
        // one after the other, not recursively
        while let Some(mut key) = link.take() {
            *link = key.next.take();
        }
    }
}

/// the command crypto_hostkeys
///
/// # Safety
/// As the others.
#[no_mangle]
pub unsafe extern "C" fn xrs_crypto_hostkeys_print() {
    let g = globals();
    for link in &*TABLE.0.get() {
        let mut link = link;
        while let Some(k) = link {
            let text = address_text(&k.address);
            Con_Printf(c"%d %s@%.*s %s\n".as_ptr(), k.aeslevel, k.idfp.as_ptr(), *g.keyfp_recommended_length, g.fingerprint(k.key as usize).as_ptr(), text.as_ptr());
            link = &k.next;
        }
    }
}

/// Crypto_RetrieveHostKey: false if the server's key isn't known. All pointers but the first may be null.
///
/// # Safety
/// The buffers have the sizes given, which are not 0.
#[no_mangle]
pub unsafe extern "C" fn xrs_crypto_hostkey(address: &Address, key: Option<&mut c_int>, keyfp: *mut u8, keyfp_size: usize, idfp: *mut u8, idfp_size: usize, aeslevel: Option<&mut c_int>, issigned: Option<&mut bool>) -> bool {
    if !xrs_crypto_available() {
        return false;
    }
    let Some(known) = find(address) else { return false };
    if let Some(key) = key {
        *key = known.key;
    }
    for (out, size, text) in [(keyfp, keyfp_size, globals().fingerprint(known.key as usize)), (idfp, idfp_size, &known.idfp)] {
        if !out.is_null() && size != 0 {
            strlcpy(core::slice::from_raw_parts_mut(out, size), until_nul(text), c"Crypto_RetrieveHostKey");
        }
    }
    if let Some(aeslevel) = aeslevel {
        *aeslevel = known.aeslevel;
    }
    if let Some(issigned) = issigned {
        *issigned = known.issigned;
    }
    true
}
