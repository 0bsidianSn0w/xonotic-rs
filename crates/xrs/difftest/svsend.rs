// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/svsend_diff.rs. What the server sends and reads is compiled twice: as the original C
// (svsend_C_*) and with XRS_RUST as the engine's callers of the Rust (svsend_R_*). Each has svsend_driver.c behind it,
// which stands in for the rest of the engine, and its own copies of the message functions.
use crate::difftest::{compile_engine_c, function};
use std::collections::BTreeSet;
use std::path::Path;

/// compiled whole
const FILES: [&str; 7] = ["mathlib.c", "matrixlib.c", "com_msg.c", "protocol.c", "sv_demo.c", "sv_send.c", "sv_user.c"];
/// single functions of other files
const FUNCTIONS: [(&str, &str); 10] = [
    ("common.c", "void SZ_Clear ("),
    ("common.c", "unsigned char *SZ_GetSpace ("),
    ("common.c", "void SZ_Write ("),
    ("common.c", "void Com_HexDumpToConsole("),
    ("common.c", "qbool COM_ParseToken_Simple("),
    ("common.c", "char *va("),
    ("common.c", "float Com_CalcRoll ("),
    ("sv_ccmds.c", "void SV_Name("),
    ("sv_phys.c", "int SV_GetPitchSign("),
    ("sv_ents.c", "void SV_WriteEntitiesToClient("),
];
/// The parts of files that have a wrapper for the Rust: #ifndef XRS_RUST to #endif, both sides get them. By their
/// first line after the #ifndef or a text in them.
const BLOCKS: [(&str, &str); 4] = [
    ("sv_main.c", "// MUST match effectnameindex_t in client.h"),
    ("sv_main.c", "void SV_SendServerinfo (client_t *client)"),
    ("sv_main.c", "int SV_ModelIndex(const char *s, int precachemode)"),
    ("sv_main.c", "void SV_SaveSpawnparms (void)"),
];

/// where the C is undefined
const PATCHES: [(&str, &str, &str); 1] = [
    // the client's text is the format
    ("sv_user.c", "\t\t\tSV_DropClient (true, sv.protocol == PROTOCOL_DARKPLACES8\n", "\t\t\tSV_DropClient (true, \"%s\", sv.protocol == PROTOCOL_DARKPLACES8\n"),
];

/// with the engine's default, or a value that makes more happen
const CVARS: [(&str, &str); 78] = [
    ("collision_extendmovelength", "16"),
    ("coop", "0"),
    ("deathmatch", "0"),
    ("developer", "0"),
    ("developer_networkentities", "0"),
    ("developer_networking", "0"),
    ("fraglimit", "0"),
    ("host_isclient", "0"),
    ("host_limitlocal", "0"),
    ("host_timescale", "1.0"),
    ("net_burstreserve", "0.3"),
    ("net_connecttimeout", "15"),
    ("net_usesizelimit", "2"),
    ("r_novis", "0"),
    ("r_trippy", "0"),
    ("sv_accelerate", "10"),
    ("sv_airaccel_qw", "1"),
    ("sv_airaccel_qw_stretchfactor", "0"),
    ("sv_airaccel_sideways_friction", "0"),
    ("sv_airaccelerate", "-1"),
    ("sv_aircontrol", "0"),
    ("sv_aircontrol_penalty", "0"),
    ("sv_aircontrol_power", "2"),
    ("sv_airspeedlimit_nonqw", "0"),
    ("sv_airstopaccelerate", "0"),
    ("sv_airstrafeaccel_qw", "0"),
    ("sv_airstrafeaccelerate", "0"),
    ("sv_autodemo_perclient", "0"),
    ("sv_autodemo_perclient_discardable", "0"),
    ("sv_clmovement_enable", "1"),
    ("sv_clmovement_inputtimeout", "0.1"),
    ("sv_clmovement_minping", "0"),
    ("sv_clmovement_minping_disabletime", "1000"),
    ("sv_cullentities_nevercullbmodels", "0"),
    ("sv_cullentities_pvs", "1"),
    ("sv_cullentities_stats", "0"),
    ("sv_cullentities_trace", "1"),
    ("sv_cullentities_trace_delay", "1"),
    ("sv_cullentities_trace_delay_players", "0.2"),
    ("sv_cullentities_trace_enlarge", "0"),
    ("sv_cullentities_trace_entityocclusion", "0"),
    ("sv_cullentities_trace_expand", "0"),
    ("sv_cullentities_trace_eyejitter", "16"),
    ("sv_cullentities_trace_prediction", "1"),
    ("sv_cullentities_trace_prediction_time", "0.2"),
    ("sv_cullentities_trace_samples", "2"),
    ("sv_cullentities_trace_samples_extra", "2"),
    ("sv_cullentities_trace_samples_players", "8"),
    ("sv_cullentities_trace_spectators", "0"),
    ("sv_echobprint", "1"),
    ("sv_edgefriction", "1"),
    ("sv_friction", "4"),
    ("sv_gameplayfix_gravityunaffectedbyticrate", "0"),
    ("sv_gameplayfix_nogravityonground", "0"),
    ("sv_gameplayfix_q2airaccelerate", "0"),
    ("sv_gravity", "800"),
    ("sv_idealpitchscale", "0.8"),
    ("sv_jumpvelocity", "270"),
    ("sv_maxairspeed", "30"),
    ("sv_maxairstrafespeed", "0"),
    ("sv_maxrate", "1000000"),
    ("sv_maxspeed", "320"),
    ("sv_onlycsqcnetworking", "0"),
    ("sv_playerphysicsqc", "1"),
    ("sv_qcstats", "0"),
    ("sv_rollangle", "2.0"),
    ("sv_rollspeed", "200"),
    ("sv_stepheight", "18"),
    ("sv_stopspeed", "100"),
    ("sv_warsowbunny_accel", "0.1585"),
    ("sv_warsowbunny_airforwardaccel", "1.00001"),
    ("sv_warsowbunny_backtosideratio", "0.8"),
    ("sv_warsowbunny_topspeed", "925"),
    ("sv_warsowbunny_turnaccel", "0"),
    ("sv_wateraccelerate", "-1"),
    ("sv_waterfriction", "-1"),
    ("sys_ticrate", "0.01388889"),
    ("timelimit", "0"),
];

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// the last word of `s`
fn last_word(s: &str) -> &str {
    let s = s.trim_end();
    &s[s.rfind(|c| !is_name(c)).map_or(0, |i| i + 1)..]
}

/// the functions and variables that a source file defines for others: they start in column 0
fn defined(src: &str, names: &mut BTreeSet<String>) {
    for line in src.lines() {
        let line = line.split("//").next().unwrap().trim_end();
        let first = line.split(|c| !is_name(c)).next().unwrap();
        if first.is_empty() || ["static", "typedef", "extern", "return", "struct", "enum", "union", "else", "goto", "defined", "_Static_assert"].contains(&first) {
            continue;
        }
        let declaration = line.split(['=', '[']).next().unwrap();
        let mut add = |name: &str| {
            if !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) && name != first && name != "test" {
                names.insert(name.into());
            }
        };
        if let Some(i) = declaration.find('(') {
            if !line.ends_with(';') && !line.ends_with(',') && line[..i].trim().contains([' ', '*']) {
                add(last_word(&line[..i]));
            }
        } else if line.contains([';', '=']) && declaration.contains([' ', '\t']) {
            for part in declaration.trim_end_matches(';').split(',') {
                add(last_word(part));
            }
        }
    }
}

/// the part of a file from the #ifndef XRS_RUST before `text` to its #endif
fn block<'a>(src: &'a str, text: &str) -> &'a str {
    let at = src.find(text).unwrap_or_else(|| panic!("{text} not found"));
    let start = src[..at].rfind("#ifndef XRS_RUST\n").unwrap();
    let mut depth = 0;
    let mut end = start;
    for line in src[start..].split_inclusive('\n') {
        end += line.len();
        if line.starts_with("#if") {
            depth += 1;
        } else if line.starts_with("#endif") {
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
    }
    &src[start..end]
}

pub fn build(engine: &Path, out: &Path) {
    let read = |file: &str| {
        let path = engine.join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        std::fs::read_to_string(path).unwrap()
    };
    for header in ["server.h", "progs.h", "progsvm.h", "protocol.h", "common.h", "netconn.h", "sv_demo.h", "xrs_svsend.h"] {
        read(header);
    }
    let path = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest/svsend_driver.c");
    println!("cargo:rerun-if-changed={}", path.display());
    let driver = std::fs::read_to_string(path).unwrap();

    let mut parts: String = CVARS.iter().map(|(name, _)| format!("cvar_t {name};\n")).collect();
    parts += &FUNCTIONS.iter().map(|(file, signature)| function(&read(file), signature)).collect::<String>();
    parts += &BLOCKS.iter().map(|(file, text)| block(&read(file), text).to_string()).collect::<String>();
    let mut names = BTreeSet::new();
    for file in FILES {
        defined(&read(file), &mut names);
    }
    defined(&parts, &mut names);
    defined(&driver, &mut names);
    names.insert("protocolversioninfo".into());
    names.insert("sv_autodemo_perclient_nameformat".into());
    names.remove("T");

    for (side, define) in [("C", ""), ("R", "#define XRS_RUST\n")] {
        let mut c = String::from(define);
        for n in &names {
            c += &format!("#define {n} svsend_{side}_{n}\n");
        }
        c += "#include \"quakedef.h\"\n#include \"prvm_cmds.h\"\n#include \"sv_demo.h\"\n#include \"libcurl.h\"\n#include \"csprogs.h\"\n#include \"thread.h\"\n";
        c += "#ifdef XRS_RUST\n#include \"xrs_svsend.h\"\n#endif\ncvar_t sv_autodemo_perclient_nameformat;\nextern char com_token[MAX_INPUTLINE];\nextern unsigned com_token_len;\nstatic const char *hexchar = \"0123456789ABCDEF\";\n";
        c += &parts;
        for file in FILES {
            let mut src = read(file);
            for (_, from, to) in PATCHES.iter().filter(|p| p.0 == file) {
                assert_eq!(src.matches(from).count(), 1, "{from}");
                src = src.replace(from, to);
            }
            c += &src;
        }
        c += "#define CVARS(X)";
        for (name, value) in CVARS {
            c += &format!(" X({name}, {value})");
        }
        c += &format!("\n#define T(name) svsend_{side}_test_##name\n");
        c += &driver;
        compile_engine_c(engine, out, &format!("xrs_c_svsend_{side}"), &c);
    }
}
