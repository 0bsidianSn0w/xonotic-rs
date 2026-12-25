// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! csqc.rs and menuvm.rs with the glue of csprogs.c and mvm_cmds.c against the original C: random calls of every
//! function, with the messages, the calls into QuakeC and all state they leave compared (difftest/csqc.rs).
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, CStr};

extern "C" {
    fn csq_test(seed: u64, steps: c_int) -> c_int;
    fn csq_failure_text() -> *const c_char;
    fn csq_numcalls() -> c_int;
    fn csq_count(i: c_int, n: *mut [c_int; 2]) -> *const c_char;
}

/// msg::buffer calls it for a full buffer, which the driver never makes
#[no_mangle]
unsafe extern "C" fn SZ_GetSpace(_: *mut c_char, _: c_int) -> *mut c_char {
    eprintln!("a message overflowed");
    std::process::abort()
}

// so the linker finds the port the C glue calls
struct Keep(#[allow(dead_code)] *const ());
unsafe impl Sync for Keep {}
macro_rules! keep {
    ($name:ident $module:ident $($f:ident)*) => {
        #[used]
        static $name: [Keep; [$(stringify!($f)),*].len()] = [$(Keep(xrs::$module::$f as *const ())),*];
    };
}
keep!(CSQC csqc xrs_csqc_preventleaks xrs_csqc_updatedamage xrs_csqc_updatenetworktimes xrs_csqc_updateintermission xrs_csqc_updateshowingscores
    xrs_csqc_inputevent xrs_csqc_updateview xrs_csqc_drawhud xrs_csqc_parse_tempentity xrs_csqc_parse_stuffcmd xrs_csqc_parse_centerprint
    xrs_csqc_addprinttext xrs_csqc_event_sound xrs_csqc_end_increase_edicts xrs_csqc_init_edict xrs_csqc_free_edict xrs_csqc_count_edicts
    xrs_csqc_downloadpacket xrs_csqc_start xrs_csqc_stop xrs_csqc_soundorigin xrs_csqc_transformview);
keep!(MENU menuvm xrs_mvm_getresolution xrs_mvm_getgamedirinfo xrs_mvm_getserverliststat xrs_mvm_setserverlistmaskstring
    xrs_mvm_setserverlistmasknumber xrs_mvm_getserverliststring xrs_mvm_getserverlistnumber xrs_mvm_getserverlistindexforkey);

#[test]
fn calls() {
    let mut failures = Vec::new();
    for seed in 0..200 {
        if failures.len() < 8 && unsafe { csq_test(seed, 2000) } != 0 {
            failures.push(format!("seed {seed}: {}", unsafe { CStr::from_ptr(csq_failure_text()) }.to_string_lossy()));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    for i in 0..unsafe { csq_numcalls() } {
        let mut count = [0; 2];
        let name = unsafe { CStr::from_ptr(csq_count(i, &mut count)) }.to_string_lossy();
        println!("{name:26} {:6} calls, {:5} errors", count[0], count[1]);
        assert!(count[0] - count[1] > 3000, "{name} was hardly tested: {count:?}");
    }
}
