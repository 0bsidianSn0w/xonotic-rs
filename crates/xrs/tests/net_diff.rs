// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Networking outside of a connection: connecting, the server's answers to strangers, sockets, the loopback queue and
//! the engine's side of the encryption. As in netchan_diff.rs the original C (netref_*) and the port (netxrs_*) run
//! on the same random input and their logs, which hold every byte sent and every call into the engine, must be
//! equal. The sockets are stand-ins, except in one test that uses 127.0.0.1 and ::1.
#![cfg(feature = "difftest")]

use std::ffi::{c_int, c_void};
use std::time::Instant;
use xrs as _;

type Fuzz = unsafe extern "C" fn(u64, c_int);

macro_rules! both {
    ($($reference:ident $port:ident ($($a:ident: $t:ty),*) $(-> $r:ty)?;)*) => {
        extern "C" { $(fn $reference($($a: $t),*) $(-> $r)?; fn $port($($a: $t),*) $(-> $r)?;)* }
    };
}
both! {
    netref_net_log_take netxrs_net_log_take(p: *mut *const u8) -> usize;
    netref_net_fuzz_client netxrs_net_fuzz_client(seed: u64, rounds: c_int);
    netref_net_fuzz_connect netxrs_net_fuzz_connect(seed: u64, rounds: c_int);
    netref_net_fuzz_ports netxrs_net_fuzz_ports(seed: u64, rounds: c_int);
    netref_net_bench_server_setup netxrs_net_bench_server_setup();
    netref_net_bench_server netxrs_net_bench_server(text: *const u8, n: c_int, times: c_int);
    cryptref_crypt_log_take cryptxrs_crypt_log_take(p: *mut *const u8) -> usize;
    cryptref_crypt_fuzz_handshake cryptxrs_crypt_fuzz_handshake(seed: u64, rounds: c_int);
    cryptref_crypt_fuzz_hostkeys cryptxrs_crypt_fuzz_hostkeys(seed: u64, rounds: c_int);
    cryptref_crypt_fuzz_packets cryptxrs_crypt_fuzz_packets(seed: u64, rounds: c_int);
    cryptref_crypt_fuzz_loopback cryptxrs_crypt_fuzz_loopback(seed: u64, rounds: c_int);
    cryptref_crypt_socket cryptxrs_crypt_socket(what: c_int, family: c_int, port: c_int, data: *mut u8, n: c_int) -> c_int;
    cryptref_crypt_bench_setup cryptxrs_crypt_bench_setup(aes: c_int);
    cryptref_crypt_bench_packet cryptxrs_crypt_bench_packet(n: c_int, times: c_int);
    cryptref_crypt_bench_loopback cryptxrs_crypt_bench_loopback(n: c_int, times: c_int);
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

unsafe fn log(take: Take) -> &'static [u8] {
    let mut p = std::ptr::null();
    let n = take(&mut p);
    std::slice::from_raw_parts(p, n)
}

/// Runs a driver on both sides. `wanted`: texts that have to turn up in the logs, so that the input reaches
/// what it is meant to.
fn compare(name: &str, reference: Fuzz, port: Fuzz, seeds: u64, rounds: c_int, wanted: &[&str]) {
    compare_logs(name, reference, port, (netref_net_log_take, netxrs_net_log_take), seeds, rounds, wanted)
}

type Take = unsafe extern "C" fn(*mut *const u8) -> usize;

fn compare_logs(name: &str, reference: Fuzz, port: Fuzz, take: (Take, Take), seeds: u64, rounds: c_int, wanted: &[&str]) {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut missing: Vec<&str> = wanted.to_vec();
    for seed in 0..seeds {
        let (a, b) = unsafe {
            reference(seed, rounds);
            port(seed, rounds);
            (log(take.0), log(take.1))
        };
        if a != b {
            let at = a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
            // a few whole lines before the difference, then what each side has
            let from = a[..at].iter().rev().enumerate().filter(|(_, &c)| c == b'\n').nth(6).map_or(0, |(n, _)| at - n);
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
fn client_matches() {
    let wanted = [
        "received, sending connect request back", "sending QuakeWorld connect request", "ignoring challenge message", "ignoring accept message", "ignoring reject message", "ignoring c message", "ignoring j message", "ignoring n message",
        "ignoring CCREP_ACCEPT", "ignoring CCREP_REJECT", "ignoring CCREP_RCON", "Connect: rejected by", "Connection established", "Authenticated", "CL_ForwardToServer new", "Connected to ProQuake 3.", "QW print command", "QW server status",
        "Connect: failed, no reply", "1 retry left", "retries left", "failed: challenge request timed out", "CL_DisconnectEx 1 Connection timed out", "CL_Parse", "Received ping from", "received CCREP_PLAYER_INFO", "received CCREP_RULE_INFO", "LHNET_Read(", "LHNET_Write(",
        "dpvsnprintf: truncated", "no room for", "ffffffff7372636f6e20484d41432d4d4434204348414c4c454e474520", "from unrecognised master", "rand",
    ];
    compare("client", netref_net_fuzz_client, netxrs_net_fuzz_client, 60, 600, &wanted);
}

#[test]
fn server_matches() {
    let wanted = [
        "reject Wrong game protocol", "reject Server is full", "reject Attempt to change key", "Attempt to downgrade crypto.\" to", "sending \"accept\"", "sending duplicate accept", "duplicate CCREP_ACCEPT", "sending CCREP_ACCEPT", "Incompatible version", "sending CCREP_REJECT \"Server is full",
        "SV_ConnectClient 0", "SV_ConnectClient 2", "SV_SendServerinfo", "sent us the message", "connection to 7.7.0.", "finish", "sending \"reject ", "CCREP_SERVER_INFO", "CCREQ_PLAYER_INFO", "CCREQ_RULE_INFO", "exec ", "denied rcon",
        "Received ping", "SV_Read", "6865617274626561742044", "Sending reply to master", "Sending reply to client", "redirect 1", "read -1",
    ];
    compare("server", netref_net_fuzz_connect, netxrs_net_fuzz_connect, 100, 600, &wanted);
}

#[test]
fn ports_match() {
    let wanted = ["unable to open any ports", "Client unable to parse", "Server unable to parse", "Client failed to open", "Server failed to open", "Server listening", "Client opened", "Client using port", "automatically assigned", "(ERROR)", "statistics", "favorites", "timed out"];
    compare("ports", netref_net_fuzz_ports, netxrs_net_fuzz_ports, 60, 500, &wanted);
}

const CRYPT: (Take, Take) = (cryptref_crypt_log_take, cryptxrs_crypt_log_take);

#[test]
fn handshakes_match() {
    // both sides of a handshake that gets through, and all the ways it ends
    let wanted = [
        "invalid challenge in d0pk", "missing challenge in d0pk", "missing challenge in connect", "missing cnt in d0pk", "missing appended data in d0pk", "requires encryption to be not required", "requires encryption to be supported", "Invalid server key", "Invalid client key",
        "Missing client and server key", "This server requires authentication and encryption", "id_new failed", "id_copy failed", "id_start failed", "id_challenge failed", "id_response failed", "sessionkey_public_id failed", "verify failed (authentication error)", "fingerprint64_public_id failed",
        "cnt\\1 when expecting 0", "cnt\\3 when", "cnt\\5 when", "cnt\\2 when", "cnt\\4 when", "cnt\\6 when", "denial service attack", "crypto: accumulator was", "ignoring challenge message from wrong", "ignoring d0pk\\ message from wrong", "Got unknown d0_blind_id",
        "finish 1", "finish 0", "Passed an invalid", "tried to change the host key", "tried to reduce encryption", "tried to reduce signature", "host key 1", "clear 1", "= 1 10", "= 3 10",
    ];
    compare_logs("handshake", cryptref_crypt_fuzz_handshake, cryptxrs_crypt_fuzz_handshake, CRYPT, 150, 3000, &wanted);
}

#[test]
fn host_keys_match() {
    compare_logs("host keys", cryptref_crypt_fuzz_hostkeys, cryptxrs_crypt_fuzz_hostkeys, CRYPT, 40, 3000, &["key 1", "key 0", "clear 1", "clear 0", "tried to change the host key"]);
}

#[test]
fn encryption_matches() {
    let wanted = ["To be encrypted:", "Decrypted:", "HMAC mismatch", "Crypto_EncryptPacket failed", "decrypted 0", "decrypted 1", "decrypted 2", "decrypted 18", "same again", "buffer 101 ", "Crypto_DecryptPacket failed"];
    compare_logs("packets", cryptref_crypt_fuzz_packets, cryptxrs_crypt_fuzz_packets, CRYPT, 100, 3000, &wanted);
}

#[test]
fn loopback_matches() {
    compare_logs("loopback", cryptref_crypt_fuzz_loopback, cryptxrs_crypt_fuzz_loopback, CRYPT, 60, 5000, &["read -1", "read 0", "read 5", ": -1", "open 0: 1024", "open 0: 1025"]);
}

/// The original's socket and the port's talk to each other over 127.0.0.1 and ::1. The kernel picks the ports.
#[test]
fn real_sockets_work() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for family in [4, 6] {
        unsafe {
            let sides = [cryptref_crypt_socket, cryptxrs_crypt_socket];
            let ports = sides.map(|s| s(0, family, 0, std::ptr::null_mut(), 0));
            if family == 6 && ports == [-1, -1] {
                println!("no IPv6 here");
            } else {
                assert!(ports[0] > 0 && ports[1] > 0, "{ports:?}");
                for (me, other) in [(0, 1), (1, 0)] {
                    for length in [1, 100, 1400] {
                        let mut data: Vec<u8> = (0..length).map(|i| (i * 7 + me) as u8).collect();
                        assert_eq!(sides[me](1, family, ports[other], data.as_mut_ptr(), length as c_int), length as c_int);
                        let mut got = vec![0u8; 2000];
                        assert_eq!(sides[other](2, family, 0, got.as_mut_ptr(), 2000), ports[me] * 10000 + length as c_int);
                        assert_eq!(got[..length], data[..]);
                        assert_eq!(sides[other](2, family, 0, got.as_mut_ptr(), 2000), 0, "nothing more");
                    }
                }
            }
            for s in sides {
                s(3, family, 0, std::ptr::null_mut(), 0);
            }
        }
    }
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
        netref_net_bench_server_setup();
        netxrs_net_bench_server_setup();
        for text in ["getstatus 0123456789012345678901abcdef", "getinfo x", "getchallenge", "connect\\protocol\\darkplaces 3\\protocols\\DP7\\challenge\\wrong", "ack"] {
            let (p, n) = (text.as_ptr(), text.len() as c_int);
            bench(text.split(['\\', ' ']).next().unwrap(), 100, || netref_net_bench_server(p, n, 100), || netxrs_net_bench_server(p, n, 100));
        }
        for aes in [0, 1] {
            cryptref_crypt_bench_setup(aes);
            cryptxrs_crypt_bench_setup(aes);
            let name = ["authenticate and check", "encrypt and decrypt"][aes as usize];
            bench(name, 100, || cryptref_crypt_bench_packet(200, 100), || cryptxrs_crypt_bench_packet(200, 100));
        }
        bench("loopback packet", 100, || cryptref_crypt_bench_loopback(200, 100), || cryptxrs_crypt_bench_loopback(200, 100));
    }
}
