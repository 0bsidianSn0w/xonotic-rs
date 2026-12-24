// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// for tests/clinput_diff.rs: the whole of cl_input.c, twice. clinref_* is the original C (no XRS_RUST), clinxrs_* the same
// file with XRS_RUST, which calls the port; so the C side of the port is tested too. Both get the engine of
// clinput_harness.c and the real message, matrix and angle code.
use crate::difftest::{compile_engine_c, function};
use std::path::Path;

/// what cl_input.c takes from the engine (clinput_harness.c defines it)
const NAMES: &str = "cl cls host vid r_refdef prvm_prog_list gamemode key_dest key_consoleactive vid_activewindow noclip_anglehack \
    in_mouse_x in_mouse_y in_windowmouse_x in_windowmouse_y lookspring lookstrafe sensitivity freelook m_pitch m_yaw m_forward m_side \
    v_flipped vid_conwidth vid_conheight cl_prydoncursor cl_prydoncursor_notrace chase_active collision_extendmovelength sv_gravity \
    host_timescale developer_networkentities cl_rate cl_rate_burstsize Con_Print Con_Printf Host_Error CL_TraceBox CL_TraceLine \
    CL_TracePoint CL_SelectTraceLine Cmd_AddCommand Cvar_RegisterVariable V_StopPitchDrift V_StartPitchDrift_f IN_Move CL_VM_InputEvent \
    NetConn_CanSend NetConn_SendUnreliableMessage CL_DisconnectEx cl_ignoremousemoves nullcmd in_impulse in_bestweapon_info";

/// the functions, cvars and buttons that `src` defines, except the static ones and what the Rust calls by its name
fn defined(src: &str) -> Vec<String> {
    let lines: Vec<&str> = src.lines().collect();
    let last_word = |s: &str| s.trim_end().rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap().to_string();
    let mut names = Vec::new();
    for w in lines.windows(2) {
        if w[1].starts_with('{') && w[0].contains('(') && w[0].starts_with(|c: char| c.is_ascii_alphabetic()) && !w[0].starts_with("static") {
            names.push(last_word(w[0].split('(').next().unwrap()));
        }
        if let Some(rest) = w[0].strip_prefix("cvar_t ") {
            names.push(last_word(rest.split('=').next().unwrap()));
        }
        if let Some(rest) = w[0].strip_prefix("kbutton_t") {
            names.extend(rest.trim_end_matches(';').split(',').map(|n| n.trim().to_string()));
        }
    }
    names.retain(|n| !n.starts_with("xrs_") && !n.is_empty());
    names
}

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned()
    };
    println!("cargo:rerun-if-changed=difftest/clinput_harness.c");
    read("client.h");
    read("xrs_clinput.h");
    let body = read("cl_input.c");
    let (common, mathlib, matrixlib) = (read("common.c"), read("mathlib.c"), read("matrixlib.c"));

    // the engine's own code around it, the same for both
    let mut support = String::new();
    for f in ["void SZ_Clear (", "unsigned char *SZ_GetSpace (", "void SZ_Write (", "size_t dp__strlcpy("] {
        support += &function(&common, f);
    }
    support += read("com_msg.c").split_once("#include \"quakedef.h\"\n").unwrap().1;
    support += &read("com_crc16.c");
    support += &function(&mathlib, "void AngleVectors (");
    support += &crate::difftest::span(&mathlib, "void AnglesFromVectors (", "\n#endif\n}\n");
    support += &function(&mathlib, "float VectorNormalizeLength (");
    support += &function(&matrixlib, "void Matrix4x4_Transform (");
    support += &function(&matrixlib, "void Matrix4x4_OriginFromMatrix (");

    for (side, xrs) in [("clinref", false), ("clinxrs", true)] {
        let mut c = String::from("#include <stdarg.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include <math.h>\n#include <time.h>\n#include <limits.h>\n");
        if xrs {
            c += "#define XRS_RUST\n";
        }
        let mut names = defined(&body);
        names.extend(defined(&support));
        names.extend(NAMES.split_whitespace().map(String::from));
        names.sort();
        names.dedup();
        for n in &names {
            c += &format!("#define {n} {side}_{n}\n");
        }
        c += &format!("#define CLIN_API\n#define CLIN(name) {side}_test_##name\n");
        c += &body;
        c += "\n#undef XRS_RUST\n#undef snprintf\n#undef vsnprintf\n";
        c += &support;
        c += include_str!("clinput_harness.c");
        compile_engine_c(engine, out, &format!("xrs_c_{side}"), &c);
    }
}
