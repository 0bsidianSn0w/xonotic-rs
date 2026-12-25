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

//! xrs_crypto_t and the callbacks of crypto.c. With the difftest feature they link to cryptxrs_*, see difftest/crypto.rs.

use crate::netchan::address::Address;
use crate::netchan::channel::Crypto;
use crate::netchan::rcon::Challenge;
use crate::netchan::state::{Cvar, CHALLENGES};
use crate::netchan::text::until_nul;
use core::ffi::{c_char, c_int, c_ulong, c_void};

/// MAX_PUBKEYS
pub const KEYS: usize = 16;
/// a fingerprint (FP64_SIZE characters) and its terminator
pub type Fingerprint = [u8; 45];
/// DHKEY_SIZE
pub const DHKEY: usize = 16;

/// d0_blind_id_t of the library
pub type BlindId = c_void;

/// xrs_crypto_t: addresses of globals and cvars
#[repr(C)]
pub struct Globals {
    pubkeys: *const [*const BlindId; KEYS],
    pubkeys_fp64: *const [Fingerprint; KEYS],
    pubkeys_havepriv: *const [bool; KEYS],
    pubkeys_havesig: *const [bool; KEYS],
    pubkeys_priv_fp64: *const [Fingerprint; KEYS],
    challenge_append: *const [u8; 1400],
    challenge_append_length: *const usize,
    /// cls.crypto
    pub client: *mut Crypto,
    pub connect_trying: *const bool,
    pub connect_address: *const Address,
    pub connect_nextsendtime: *mut f64,
    /// host.realtime
    realtime: *const f64,
    pub challenges: *const [Challenge; CHALLENGES],
    pub keyfp_recommended_length: *const c_int,
    pub aeslevel: Cvar,
    pub servercpupercent: Cvar,
    pub servercpumaxtime: Cvar,
    pub servercpudebug: Cvar,
    pub developer_networking: Cvar,
    pub net_sourceaddresscheck: Cvar,
    pub sv_public: Cvar,
}

// SAFETY: a table of addresses. The engine guards what they point to as it did for the C.
unsafe impl Sync for Globals {}

/// The functions of d0_rijndael. `rk` has 44 values for the 128 bit keys used here.
#[repr(C)]
pub struct Rijndael {
    pub setup_encrypt: unsafe extern "C" fn(rk: *mut c_ulong, key: *const u8, keybits: c_int) -> c_int,
    pub setup_decrypt: unsafe extern "C" fn(rk: *mut c_ulong, key: *const u8, keybits: c_int) -> c_int,
    pub encrypt: unsafe extern "C" fn(rk: *const c_ulong, rounds: c_int, plain: *const u8, crypted: *mut u8),
    pub decrypt: unsafe extern "C" fn(rk: *const c_ulong, rounds: c_int, crypted: *const u8, plain: *mut u8),
}

unsafe extern "C" {
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_xrs_crypto")]
    static xrs_crypto: Globals;

    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_Con_Printf")]
    pub fn Con_Printf(fmt: *const c_char, ...);
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_Con_DPrintf")]
    pub fn Con_DPrintf(fmt: *const c_char, ...);
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_Com_HexDumpToConsole")]
    pub fn Com_HexDumpToConsole(data: *const u8, size: c_int);
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_Sys_DirtyTime")]
    pub fn Sys_DirtyTime() -> f64;

    /// whether the library d0_blind_id is there; if not, none of the xrs_d0 functions may be called
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_xrs_crypto_available")]
    pub fn xrs_crypto_available() -> bool;
    /// HMAC-SHA-256 with a key of DHKEY bytes; false if it failed
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_xrs_crypto_hmac")]
    pub fn xrs_crypto_hmac(out: *mut [u8; 32], data: *const u8, length: c_int, key: *const [u8; DHKEY]) -> bool;
    /// the library d0_rijndael; false if it isn't there
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_xrs_crypto_rijndael")]
    pub fn xrs_crypto_rijndael(functions: *mut Rijndael) -> bool;

    // d0_blind_id_*, with the parameters that are always the same left out. `out_len` is the room for the output, and
    // then its length. 0 means that it failed.
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_xrs_d0_new")]
    pub fn xrs_d0_new() -> *mut BlindId;
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_xrs_d0_free")]
    pub fn xrs_d0_free(id: *mut BlindId);
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_xrs_d0_copy")]
    pub fn xrs_d0_copy(id: *mut BlindId, from: *const BlindId) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_xrs_d0_start")]
    pub fn xrs_d0_start(id: *mut BlindId, out: *mut u8, out_len: *mut usize) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_xrs_d0_challenge")]
    pub fn xrs_d0_challenge(id: *mut BlindId, data: *const u8, len: usize, out: *mut u8, out_len: *mut usize) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_xrs_d0_response")]
    pub fn xrs_d0_response(id: *mut BlindId, data: *const u8, len: usize, out: *mut u8, out_len: *mut usize) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_xrs_d0_verify")]
    pub fn xrs_d0_verify(id: *mut BlindId, data: *const u8, len: usize, message: *mut u8, message_len: *mut usize, issigned: *mut c_int) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_xrs_d0_fingerprint")]
    pub fn xrs_d0_fingerprint(id: *const BlindId, out: *mut u8, out_len: *mut usize) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "cryptxrs_xrs_d0_sessionkey")]
    pub fn xrs_d0_sessionkey(id: *const BlindId, out: *mut u8, out_len: *mut usize) -> c_int;
}

#[inline(always)]
pub fn globals() -> &'static Globals {
    // SAFETY: a constant of crypto.c
    unsafe { &xrs_crypto }
}

/// Whether d0_rijndael is there, which encryption needs.
pub unsafe fn can_encrypt() -> bool {
    let mut functions = core::mem::MaybeUninit::uninit();
    xrs_crypto_rijndael(functions.as_mut_ptr())
}

impl Globals {
    pub unsafe fn realtime(&self) -> f64 {
        *self.realtime
    }

    /// crypto_aeslevel, 0 without the library
    pub unsafe fn level(&self) -> c_int {
        if can_encrypt() { self.aeslevel.integer() } else { 0 }
    }

    /// Key `i`, or null. Keys are for making signatures: whoever has an ID that this key signed can prove it.
    pub unsafe fn key(&self, i: usize) -> *const BlindId {
        (*self.pubkeys)[i]
    }

    /// the fingerprint of key `i`
    pub unsafe fn fingerprint(&self, i: usize) -> &'static Fingerprint {
        &(*self.pubkeys_fp64)[i]
    }

    /// whether we have an ID (a private key) for key `i`
    pub unsafe fn has_id(&self, i: usize) -> bool {
        (*self.pubkeys_havepriv)[i]
    }

    /// whether that ID is signed
    pub unsafe fn id_is_signed(&self, i: usize) -> bool {
        (*self.pubkeys_havesig)[i]
    }

    /// the fingerprint of that ID
    pub unsafe fn id_fingerprint(&self, i: usize) -> &'static Fingerprint {
        &(*self.pubkeys_priv_fp64)[i]
    }

    /// the keys with this fingerprint
    pub unsafe fn keys_with<'a>(&'a self, fingerprint: &'a [u8]) -> impl DoubleEndedIterator<Item = usize> + 'a {
        (0..KEYS).filter(move |&i| !self.key(i).is_null() && until_nul(self.fingerprint(i)) == fingerprint)
    }

    /// what a challenge of the server has behind it: the keys it knows
    pub unsafe fn challenge_append(&self) -> &'static [u8] {
        &(&*self.challenge_append)[..*self.challenge_append_length]
    }
}
