// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Networking: netconn.c, lhnet.c's addresses, hmac.c and mdfour.c as they were (netref_*) against the same files with
//! the port (netxrs_*). The drivers in difftest/netchan_harness.c run both on the same random input: packets that are
//! right, forged, cut and corrupt. Their logs hold every packet sent, every call into the engine with its arguments,
//! all console output, and after every step a hash of the whole connection, server list or flood list. Nothing here
//! opens a socket.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, c_void};
use std::hint::black_box;
use std::time::Instant;
use xrs::netchan::md4::{base64_hash, hmac_md4, md4};

type Fuzz = unsafe extern "C" fn(u64, c_int);

macro_rules! both {
    ($($reference:ident $port:ident ($($a:ident: $t:ty),*) $(-> $r:ty)?;)*) => {
        extern "C" { $(fn $reference($($a: $t),*) $(-> $r)?; fn $port($($a: $t),*) $(-> $r)?;)* }
    };
}
both! {
    netref_net_log_take netxrs_net_log_take(p: *mut *const u8) -> usize;
    netref_net_fuzz_channel netxrs_net_fuzz_channel(seed: u64, rounds: c_int);
    netref_net_fuzz_list netxrs_net_fuzz_list(seed: u64, rounds: c_int);
    netref_net_fuzz_server netxrs_net_fuzz_server(seed: u64, rounds: c_int);
    netref_net_fuzz_address netxrs_net_fuzz_address(seed: u64, rounds: c_int);
    netref_net_fuzz_hash netxrs_net_fuzz_hash(seed: u64, rounds: c_int);
    netref_net_bench_hash netxrs_net_bench_hash(out: *mut u8, data: *const u8, n: c_int);
    netref_net_bench_hmac netxrs_net_bench_hmac(out: *mut u8, data: *const u8, n: c_int);
    netref_net_bench_address netxrs_net_bench_address(a: *mut u8, s: *const c_char) -> c_int;
    netref_net_bench_list_setup netxrs_net_bench_list_setup(servers: c_int);
    netref_net_bench_known netxrs_net_bench_known(servers: c_int);
    netref_net_bench_rebuild netxrs_net_bench_rebuild() -> u32;
    netref_net_bench_channel_setup netxrs_net_bench_channel_setup();
    netref_net_bench_channel netxrs_net_bench_channel(packets: c_int, size: c_int);
}

extern "C" {
    fn netref_InfoString_GetValue(s: *const u8, key: *const c_char, out: *mut u8, size: usize) -> usize;
}

extern "C" {
    fn netxrs_SZ_GetSpace(buf: *mut c_void, length: c_int) -> *mut c_void;
}
/// the message code of the port calls it by the engine's name
#[no_mangle]
unsafe extern "C" fn SZ_GetSpace(buf: *mut c_void, length: c_int) -> *mut c_void {
    netxrs_SZ_GetSpace(buf, length)
}

/// the engine's globals exist once per copy
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

unsafe fn log(take: unsafe extern "C" fn(*mut *const u8) -> usize) -> &'static [u8] {
    let mut p = std::ptr::null();
    let n = take(&mut p);
    std::slice::from_raw_parts(p, n)
}

/// Runs a driver on both sides. `wanted`: texts that have to turn up in the logs, so that the input reaches
/// what it is meant to.
fn compare(name: &str, reference: Fuzz, port: Fuzz, seeds: u64, rounds: c_int, wanted: &[&str]) {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut missing: Vec<&str> = wanted.to_vec();
    for seed in 0..seeds {
        let (a, b) = unsafe {
            reference(seed, rounds);
            port(seed, rounds);
            (log(netref_net_log_take), log(netxrs_net_log_take))
        };
        if a != b {
            let at = a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
            // a few whole lines before the difference, then what each side has
            let from = a[..at].iter().rev().enumerate().filter(|(_, &c)| c == b'\n').nth(4).map_or(0, |(n, _)| at - n);
            let show = |s: &[u8]| String::from_utf8_lossy(&s[from..(at + 200).min(s.len())]).into_owned();
            panic!("{name} seed {seed}, byte {at} of {} and {}:\n--- C\n{}\n--- Rust\n{}", a.len(), b.len(), show(a), show(b));
        }
        assert!(!a.is_empty());
        if !missing.is_empty() {
            let text = String::from_utf8_lossy(a);
            missing.retain(|w| !text.contains(w));
        }
    }
    assert!(missing.is_empty(), "{name}: never seen: {missing:?}");
}

#[test]
fn channel_matches() {
    let wanted = ["reliable message too big", "message too big", "too big for message buffer", "client sending reliable", "cansend 0", "cansend 1", "= 2", "= 1", "= 0", "= -1", "rand"];
    compare("channel", netref_net_fuzz_channel, netxrs_net_fuzz_channel, 80, 500, &wanted);
}

#[test]
fn server_list_matches() {
    let wanted = [
        "Received DarkPlaces server list (extended) from", "End Of Transmission (extended)", "Requesting info from DarkPlaces server [2001:", "Received out of order", "End Of Transmission", "Starting to query servers early", "Error while parsing", "unlisted DarkPlaces", "unlisted server", "querying ", "Bad serverlist_sortbyfield",
        "CompareInt: Bad op", "CompareStr: Bad op", "without players block", "src string unterminated", "Requesting info from DarkPlaces", "Requesting info from QuakeWorld", "fav 1", "evil|",
        "unrecognised master", "Removing timed out", "[2001:",
    ];
    compare("list", netref_net_fuzz_list, netxrs_net_fuzz_list, 150, 400, &wanted);
}

#[test]
fn server_matches() {
    let wanted = [
        "server received restricted rcon (username ", "server received rcon (username ", "server received rcon command", "server received restricted rcon command", "denied rcon", "exec status", "exec map x", "exec restart now",
        "status 2800 1", "dpvsnprintf: truncated", "ffffffff6368616c6c656e676520", "SV_Read", "\ntime",
    ];
    compare("server", netref_net_fuzz_server, netxrs_net_fuzz_server, 150, 400, &wanted);
}

#[test]
fn addresses_match() {
    compare("address", netref_net_fuzz_address, netxrs_net_fuzz_address, 100, 3000, &["= 0", "= 1", "compare -1", "compare 1", "compare 0", "text -1"]);
}

#[test]
fn hashes_match() {
    compare("hash", netref_net_fuzz_hash, netxrs_net_fuzz_hash, 10, 3000, &[]);
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// RFC 1320, and HMAC (RFC 2104) with the values RFC 2202 uses for MD5 and SHA-1 (it has none for MD4): those are
/// checked against the definition, H(K^opad, H(K^ipad, text)).
#[test]
fn rfc_vectors() {
    for (text, hash) in [
        ("", "31d6cfe0d16ae931b73c59d7e0c089c0"),
        ("a", "bde52cb31de33e46245e05fbdbd6fb24"),
        ("abc", "a448017aaf21d8525fc10ae87aa6729d"),
        ("message digest", "d9130a8164549fe818874806e1c7014b"),
        ("abcdefghijklmnopqrstuvwxyz", "d79e1c308aa5bbcdeea8ed63df412da9"),
        ("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789", "043f8582f241db351ce627e153e7f0e4"),
        ("12345678901234567890123456789012345678901234567890123456789012345678901234567890", "e33b4ddc9c38f2199c3e7b164fcc0536"),
    ] {
        assert_eq!(hex(&md4(text.as_bytes())), hash);
    }
    let cases: [(Vec<u8>, Vec<u8>); 5] = [
        (vec![0x0b; 16], b"Hi There".to_vec()),
        (b"Jefe".to_vec(), b"what do ya want for nothing?".to_vec()),
        (vec![0xaa; 16], vec![0xdd; 50]),
        (vec![0xaa; 80], b"Test Using Larger Than Block-Size Key - Hash Key First".to_vec()),
        (vec![0xaa; 64], vec![1; 64]),
    ];
    for (key, text) in cases {
        let mut k = if key.len() > 64 { md4(&key).to_vec() } else { key.clone() };
        k.resize(64, 0);
        let pad = |x: u8| k.iter().map(|c| c ^ x).collect::<Vec<u8>>();
        let inner = md4(&[pad(0x36), text.clone()].concat());
        assert_eq!(hmac_md4(&key, &text), md4(&[pad(0x5c), inner.to_vec()].concat()));
    }
    assert_eq!(&base64_hash(b"\x00\x10\x83\x10\x51\x87\x20\x92\x8b\x30\xd3\x8f\x41\x14\x93\xff"), b"ABCDEFGHIJKLMNOPQRST/w");
}

/// Info strings of every ending, also in the middle of a pair, where the C goes on behind the terminator.
#[test]
fn info_strings_match() {
    let pieces: [&[u8]; 9] = [b"\\", b"\\", b"\\", b"key", b"ke", b"keys", b"\0", b"a value", b"\\key\\"];
    let mut seed = 1u64;
    let mut found = 0;
    for _ in 0..500_000 {
        let mut s = Vec::new();
        for _ in 0..12 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            s.extend_from_slice(pieces[(seed >> 33) as usize % 9]);
        }
        let ours = xrs::netchan::infostring::value(&s, b"key", 9).to_vec();
        s.resize(200, 0); // the C needs an end
        let mut out = [1u8; 10];
        let n = unsafe { netref_InfoString_GetValue(s.as_ptr(), c"key".as_ptr(), out.as_mut_ptr(), 10) };
        let c = out.split(|&b| b == 0).next().unwrap();
        assert_eq!(ours, c, "{} {n}", s.escape_ascii());
        found += !c.is_empty() as u32;
    }
    assert!(found > 10_000, "{found}");
}

/// fastest of many alternating runs, in ns per item
fn bench(name: &str, items: usize, reference: impl Fn(), port: impl Fn()) {
    let (mut c, mut r) = (f64::MAX, f64::MAX);
    for _ in 0..200 {
        for (f, best) in [(&reference as &dyn Fn(), &mut c), (&port, &mut r)] {
            let t = Instant::now();
            f();
            *best = best.min(t.elapsed().as_nanos() as f64 / items as f64);
        }
    }
    println!("{name:32} C {c:9.1} ns  Rust {r:9.1} ns  C/Rust {:.2}", c / r);
}

#[test]
#[ignore]
fn benchmark() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let data = vec![7u8; 1 << 16];
        let mut out = [[0u8; 16]; 2];
        let [oa, ob] = &mut out;
        let (oa, ob) = (oa.as_mut_ptr(), ob.as_mut_ptr());
        bench("md4 64 KB", 1, || netref_net_bench_hash(oa, data.as_ptr(), 65536), || netxrs_net_bench_hash(ob, data.as_ptr(), 65536));
        for n in [8, 300] {
            bench(&format!("hmac-md4 {n} bytes"), 100, || for _ in 0..100 { netref_net_bench_hmac(oa, data.as_ptr(), n) }, || for _ in 0..100 { netxrs_net_bench_hmac(ob, data.as_ptr(), n) });
        }
        let mut a = [[0u8; 264]; 2];
        let [aa, ab] = &mut a;
        let (aa, ab) = (aa.as_mut_ptr(), ab.as_mut_ptr());
        let s = c"123.45.67.89:26000".as_ptr();
        bench("address from and to text", 100, || for _ in 0..100 { black_box(netref_net_bench_address(aa, s)); }, || for _ in 0..100 { black_box(netxrs_net_bench_address(ab, s)); });
        netref_net_bench_list_setup(600);
        netxrs_net_bench_list_setup(600);
        bench("known server, 600 in the list", 600, || netref_net_bench_known(600), || netxrs_net_bench_known(600));
        bench("rebuild view, 600 servers", 600, || { black_box(netref_net_bench_rebuild()); }, || { black_box(netxrs_net_bench_rebuild()); });
        netref_net_bench_channel_setup();
        netxrs_net_bench_channel_setup();
        for size in [60, 1300] {
            bench(&format!("packet there, {size} bytes"), 100, || netref_net_bench_channel(100, size), || netxrs_net_bench_channel(100, size));
        }
    }
}
