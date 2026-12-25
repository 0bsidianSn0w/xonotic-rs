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

//! Encrypting and checking the packets of an authenticated connection. Without encryption (AES) a packet has 16 bytes
//! of HMAC-SHA-256 in front. With it there is a byte that says how much longer the packet has become, 15 bytes of
//! HMAC, which are the start value too, and the data in blocks of 16 bytes (CBC).
//!
//! 16 bytes of a hash can look like the header of a control packet. The first bit is flipped then.

use super::engine::*;
use crate::netchan::channel::Crypto;
use core::ffi::{c_int, c_ulong};
use core::mem::MaybeUninit;

const BLOCK: usize = 16;
const KEYBITS: c_int = DHKEY as c_int * 8;
/// D0_RIJNDAEL_NROUNDS and D0_RIJNDAEL_RKLENGTH of 128
const ROUNDS: c_int = 10;
const ROUNDKEYS: usize = 44;

type Block = [u8; BLOCK];

fn xor(a: Block, b: Block) -> Block {
    (u128::from_ne_bytes(a) ^ u128::from_ne_bytes(b)).to_ne_bytes()
}

/// Encrypts `src` to `dst`, which has room for whole blocks. The last one is filled up with zeros.
unsafe fn encrypt(aes: &Rijndael, key: &[u8; DHKEY], start: Block, src: &[u8], dst: *mut u8) {
    let mut rk = MaybeUninit::<[c_ulong; ROUNDKEYS]>::uninit();
    let rk = rk.as_mut_ptr() as *mut c_ulong;
    (aes.setup_encrypt)(rk, key.as_ptr(), KEYBITS);
    let mut last = start;
    for (i, part) in src.chunks(BLOCK).enumerate() {
        let mut block = [0; BLOCK];
        block[..part.len()].copy_from_slice(part);
        let block = xor(block, last);
        (aes.encrypt)(rk, ROUNDS, block.as_ptr(), last.as_mut_ptr());
        (dst.add(i * BLOCK) as *mut Block).write_unaligned(last);
    }
}

/// Decrypts whole blocks from `src` to `dst` until that is full.
unsafe fn decrypt(aes: &Rijndael, key: &[u8; DHKEY], start: Block, src: &[u8], dst: *mut u8, len: usize) {
    let mut rk = MaybeUninit::<[c_ulong; ROUNDKEYS]>::uninit();
    let rk = rk.as_mut_ptr() as *mut c_ulong;
    (aes.setup_decrypt)(rk, key.as_ptr(), KEYBITS);
    let mut last = start;
    for (i, crypted) in src[..len.next_multiple_of(BLOCK)].chunks_exact(BLOCK).enumerate() {
        let crypted: Block = crypted.try_into().unwrap();
        let mut block = [0; BLOCK];
        (aes.decrypt)(rk, ROUNDS, crypted.as_ptr(), block.as_mut_ptr());
        let plain = xor(block, last);
        core::ptr::copy_nonoverlapping(plain.as_ptr(), dst.add(i * BLOCK), BLOCK.min(len - i * BLOCK));
        last = crypted;
    }
}

unsafe fn hmac(crypto: &Crypto, data: *const u8, len: usize) -> Option<[u8; 32]> {
    let mut hash = [0; 32];
    xrs_crypto_hmac(&mut hash, data, len as c_int, &crypto.dhkey).then_some(hash)
}

/// how a control packet of this length starts: that of QuakeWorld, and NetQuake's
fn is_control(start: u32, len: usize) -> bool {
    start == 0xffffffff || start == 0x80000000u32.wrapping_add(len as u32)
}

unsafe fn log(what: &core::ffi::CStr, data: *const u8, len: usize) {
    if globals().developer_networking.integer() != 0 {
        Con_Printf(what.as_ptr());
        Com_HexDumpToConsole(data, len as c_int);
    }
}

/// Crypto_EncryptPacket: the packet to send, `src` itself if the connection isn't authenticated, or null if there isn't
/// enough room.
///
/// # Safety
/// `src` has `src_len` bytes, `dst` room for `dst_size`, and they don't overlap.
#[no_mangle]
pub unsafe extern "C" fn xrs_crypto_encrypt(crypto: &Crypto, src: *const u8, src_len: usize, dst: *mut u8, dst_len: &mut usize, dst_size: usize) -> *const u8 {
    if !crypto.authenticated {
        *dst_len = src_len;
        return src;
    }
    let overhead = if crypto.use_aes { 32 } else { BLOCK };
    if crypto.use_aes {
        log(c"To be encrypted:\n", src, src_len);
    }
    let hash = if src_len + overhead > dst_size { None } else { hmac(crypto, src, src_len) };
    let mut aes = MaybeUninit::uninit();
    let (Some(hash), true) = (hash, !crypto.use_aes || xrs_crypto_rijndael(aes.as_mut_ptr())) else {
        Con_Printf(c"Crypto_EncryptPacket failed (not enough space: %d bytes in, %d bytes out)\n".as_ptr(), src_len as c_int, dst_size as c_int);
        return core::ptr::null();
    };
    let mut header: Block = hash[..BLOCK].try_into().unwrap();
    if crypto.use_aes {
        *dst_len = src_len.next_multiple_of(BLOCK) + BLOCK;
        header[0] = (*dst_len - src_len) as u8;
        header[1..].copy_from_slice(&hash[..15]);
        encrypt(aes.assume_init_ref(), &crypto.dhkey, header, core::slice::from_raw_parts(src, src_len), dst.add(BLOCK));
    } else {
        *dst_len = src_len + BLOCK;
        core::ptr::copy_nonoverlapping(src, dst.add(BLOCK), src_len);
        if is_control(u32::from_be_bytes(header[..4].try_into().unwrap()), *dst_len) {
            header[0] ^= 0x80;
        }
    }
    (dst as *mut Block).write_unaligned(header);
    dst
}

/// Crypto_DecryptPacket: the data of a packet, in `dst` or in `src`; `src` itself if the connection isn't authenticated;
/// null for control packets and if it is not from the other side.
///
/// # Safety
/// `src` has `src_len` bytes, `dst` room for `dst_size`, and they don't overlap.
#[no_mangle]
pub unsafe extern "C" fn xrs_crypto_decrypt(crypto: &Crypto, src: *const u8, src_len: usize, dst: *mut u8, dst_len: &mut usize, dst_size: usize) -> *const u8 {
    let null = core::ptr::null();
    let packet = core::slice::from_raw_parts(src, src_len);
    // (the engine's packets are never shorter)
    let start = packet.first_chunk().map_or(0, |b| u32::from_be_bytes(*b));
    if is_control(start, src_len) {
        return null;
    }
    if !crypto.authenticated {
        *dst_len = src_len;
        return src;
    }
    let mut aes = MaybeUninit::uninit();
    let blocks = !crypto.use_aes || (src_len % BLOCK == 0 && xrs_crypto_rijndael(aes.as_mut_ptr()));
    let (Some((header, data)), true) = (packet.split_first_chunk::<BLOCK>(), blocks) else {
        Con_Printf(c"Crypto_DecryptPacket failed (not enough space: %d bytes in, %d bytes out)\n".as_ptr(), src_len as c_int, dst_size as c_int);
        return null;
    };
    let len = src_len.wrapping_sub(if crypto.use_aes { header[0] as usize } else { BLOCK });
    *dst_len = len;
    if dst_size < len || len > data.len() {
        Con_Printf(c"Crypto_DecryptPacket failed (not enough space: %d bytes in, %d->%d bytes out)\n".as_ptr(), src_len as c_int, len as c_int, dst_size as c_int);
        return null;
    }

    if crypto.use_aes {
        decrypt(aes.assume_init_ref(), &crypto.dhkey, *header, data, dst, len);
        let Some(hash) = hmac(crypto, dst, len) else {
            Con_Printf(c"HMAC fail\n".as_ptr());
            return null;
        };
        if header[1..] != hash[..15] {
            Con_Printf(c"HMAC mismatch\n".as_ptr());
            return null;
        }
        log(c"Decrypted:\n", dst, len);
        return dst;
    }

    let Some(mut hash) = hmac(crypto, data.as_ptr(), len) else {
        Con_Printf(c"HMAC fail\n".as_ptr());
        Com_HexDumpToConsole(src, src_len as c_int);
        return null;
    };
    if header[..] != hash[..BLOCK] {
        // the bit may have been flipped
        hash[0] ^= 0x80;
        if !is_control(start ^ 0x80000000, src_len) || header[..] != hash[..BLOCK] {
            Con_Printf(c"HMAC mismatch\n".as_ptr());
            Com_HexDumpToConsole(src, src_len as c_int);
            return null;
        }
    }
    data.as_ptr()
}
