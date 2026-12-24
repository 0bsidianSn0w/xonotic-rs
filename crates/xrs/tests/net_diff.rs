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

use std::ffi::c_int;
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
    }
}
