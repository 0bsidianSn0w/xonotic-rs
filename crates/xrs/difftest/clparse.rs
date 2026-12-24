// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// for tests/clparse_diff.rs: the whole of cl_parse.c and cl_demo.c, twice. clpref_* is the original C (no XRS_RUST),
// clpxrs_* the same files with XRS_RUST, which call the port; so the C side of the port is tested too. Both get the
// engine of clparse_harness.c and the real functions for messages, infostrings and text.
use crate::difftest::{compile_engine_c, function};
use std::path::Path;

/// names of both files and the harness that aren't caught by a prefix below
const NAMES: &str = "cl cls sv host sys r_refdef gamemode key_dest key_consoleactive scr_con_current vid_activewindow engineversion \
    com_token tempmempool zonemempool defaultstate palette_rgb prvm_prog_list cmdline cmd_local bgmvolume parsingerror va dpsnprintf \
    dpvsnprintf dp__strlcpy dp__strlcat dp_ustr2stp svc_strings qw_svc_strings fake_rand V_ParseDamage vec3_origin protocolversioninfo";
const PREFIXES: [&str; 47] = [
    "CL_", "cl_", "QW_CL_", "S_", "SCR_", "SHOWLMP_", "CDAudio_", "Mod_", "FS_", "Con_", "Host_", "Sys_", "SZ_", "MSG_", "COM_", "Buff", "Store", "InfoString_", "Protocol_", "Cvar_", "Cmd_", "Cbuf_", "CSQC_", "EntityFrame",
    "EntityState", "World_", "R_", "FOG_", "Curl_", "Collision_", "NetConn_", "Matrix4x4_", "MR_", "Log_", "CRC_", "_Mem_", "csqc_", "snd_", "con_", "developer_", "vid_v", "clp_", "xrs_clcb_", "Key_", "Thread_", "PRVM_", "Net_",
];
/// macros of the engine that one of the prefixes would catch (a name in capitals only is taken for one too)
const MACROS: [&str; 7] = ["MSG_ReadChar", "MSG_ReadByte", "MSG_ReadByte_opt", "MSG_ReadShort", "MSG_ReadLong", "MSG_ReadFloat", "COM_Parse"];

/// The reference, where the C's behaviour isn't defined or it never ends, made to do what the port does. Each of these
/// is a difference between the port and the original.
const PATCHES: [(&str, &str); 16] = [
    // QuakeWorld downloads: a size below 0, a buffer that doubles from 0 or beyond an int for ever
    ("	if (cl_message.readcount + (unsigned short)size > cl_message.cursize)\n", "	if (size < 0 || cl_message.readcount + size > cl_message.cursize)\n"),
    ("		unsigned char *old;\n		while (cls.qw", "		unsigned char *old;\n		long long needed = (long long)cls.qw_downloadmemorycursize + size;\n		if (needed > 1 << 30 || (needed > 0 && cls.qw_downloadmemorymaxsize <= 0)) Host_Error(\"corrupt download message\\n\");\n		while (cls.qw"),
    // without a connection there is nobody to ask for the rest of a list
    ("	if (n)\n	{\n		MSG_WriteByte(&cls.netcon->message, qw_clc_stringcmd);\n		MSG_WriteString(&cls.netcon->message, va(vabuf, sizeof(vabuf), \"modellist", "	if (n)\n	{\n		if (!cls.netcon) return;\n		MSG_WriteByte(&cls.netcon->message, qw_clc_stringcmd);\n		MSG_WriteString(&cls.netcon->message, va(vabuf, sizeof(vabuf), \"modellist"),
    ("	if (n)\n	{\n		MSG_WriteByte(&cls.netcon->message, qw_clc_stringcmd);\n		MSG_WriteString(&cls.netcon->message, va(vabuf, sizeof(vabuf), \"soundlist", "	if (n)\n	{\n		if (!cls.netcon) return;\n		MSG_WriteByte(&cls.netcon->message, qw_clc_stringcmd);\n		MSG_WriteString(&cls.netcon->message, va(vabuf, sizeof(vabuf), \"soundlist"),
    ("		cls.servermovesequence = cls.netcon->qw.incoming_sequence;\n", "		if (cls.netcon) cls.servermovesequence = cls.netcon->qw.incoming_sequence;\n"),
    // the search for sounds ends with the list
    ("		for (;cl.sound_name[cls.qw_downloadnumber][0];cls.qw_downloadnumber++)\n", "		for (;cls.qw_downloadnumber < MAX_SOUNDS && cl.sound_name[cls.qw_downloadnumber][0];cls.qw_downloadnumber++)\n"),
    // svc_downloaddata: old data in place of what is missing, no memory, 0 / 0
    ("	MSG_ReadBytes(&cl_message, size, data);\n", "	i = cl_message.badread ? 0 : bound(0, cl_message.cursize - cl_message.readcount, size);\n	memset(data + i, 0, size - i);\n	MSG_ReadBytes(&cl_message, size, data);\n"),
    ("	if (start < 0 || start > cls.qw_downloadmemorymaxsize ||\n", "	if ((size > 0 && !cls.qw_downloadmemory) || start < 0 || start > cls.qw_downloadmemorymaxsize ||\n"),
    ("	cls.qw_downloadpercent = (int)floor((start+size) * 100.0 / cls.qw_downloadmemorymaxsize);\n", "	cls.qw_downloadpercent = cls.qw_downloadmemorymaxsize ? (int)floor((start+size) * 100.0 / cls.qw_downloadmemorymaxsize) : 0;\n"),
    // a player that QuakeWorld doesn't have
    ("		cl.realplayerentity = cl.playerentity = cl.viewentity = (i & 127) + 1;\n", "		if ((i & 127) >= 32) Host_Error(\"CL_ParseServerInfo: bad player number %i\", i & 127);\n		cl.realplayerentity = cl.playerentity = cl.viewentity = (i & 127) + 1;\n"),
    // TE_EXPLOSION2 beyond the palette
    ("			if (colorLength == 0)\n				colorLength = 1;\n			CL_ParticleExplosion2", "			colorStart = max(colorStart, 0);\n			colorLength = min(max(colorLength, 1), 256 - colorStart);\n			CL_ParticleExplosion2"),
    // the server's text as a format
    ("CL_DisconnectEx(true, cls.protocol == PROTOCOL_DARKPLACES8 ?", "CL_DisconnectEx(true, \"%s\", cls.protocol == PROTOCOL_DARKPLACES8 ?"),
    // chat that doesn't fit: -1 as its length
    ("						CSQC_AddPrintText(vabuf, cl_readstring_len);", "						CSQC_AddPrintText(vabuf, strlen(vabuf));"),
    // svc_clientdata: 1 << 200, or << -1 at the end of the message, depends on the compiler
    ("			cl.stats[STAT_ACTIVEWEAPON] = (1<<MSG_ReadByte(&cl_message));", "		{\n			i = MSG_ReadByte(&cl_message);\n			cl.stats[STAT_ACTIVEWEAPON] = i < 0 ? 0 : (int)(1u << (i & 31));\n		}"),
    // a name and a ping report that are the same up to their ends
    ("name[charindex] == t[charindex];charindex++)", "name[charindex] == t[charindex] && t[charindex];charindex++)"),
    // a ping report for a player behind the last one
    ("didn't match\\n\", cl.scores[cl.parsingtextplayerindex].name, t);", "didn't match\\n\", cl.parsingtextplayerindex < cl.maxclients ? cl.scores[cl.parsingtextplayerindex].name : \"\", t);"),
];
const DEMO_PATCHES: [(&str, &str); 2] = [
    // the end of the file, also within a header
    (
        "		FS_Read(cls.demofile, &cl_message.cursize, 4);\n		cl_message.cursize = LittleLong(cl_message.cursize);\n",
        "		if (FS_Read(cls.demofile, &header, 4) != 4) { VectorCopy(cl.mviewangles[0], cl.mviewangles[1]); CL_Disconnect(); return; }\n		cl_message.cursize = header;\n",
    ),
    ("			FS_Read(cls.demofile, &f, 4);\n			cl.mviewangles[0][i] = LittleFloat(f);\n		}\n", "			if (FS_Read(cls.demofile, angles + i, 4) != 4) { CL_Disconnect(); return; }\n		}\n		VectorCopy(angles, cl.mviewangles[0]);\n"),
];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let harness = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest/clparse_harness.c");
    println!("cargo:rerun-if-changed={}", harness.display());
    let harness = std::fs::read_to_string(harness).unwrap();
    for f in ["client.h", "protocol.h", "cl_parse.h", "common.h"] {
        read(f);
    }
    let once = |s: String, (a, b): &(&str, &str)| {
        assert_eq!(s.matches(a).count(), 1, "{a}");
        s.replace(a, b)
    };
    let parse = PATCHES.iter().fold(read("cl_parse.c"), once);
    let demo = DEMO_PATCHES.iter().fold(read("cl_demo.c"), once);
    let demo = once(demo, &("	int i;\n	float f;\n\n	if (!cls.demoplayback)\n", "	int i;\n	int header; float angles[3];\n\n	if (!cls.demoplayback)\n"));
    let demo = once(demo, &("	while ((c = FS_Getc (cls.demofile)) != '\\n')\n", "	while ((c = FS_Getc (cls.demofile)) != '\\n' && c != EOF)\n"));
    // (the engine quits after the last run of a benchmark, the driver starts another one)
    let demo = once(demo, &("static void CL_FinishTimeDemo (void);\n", "static void CL_FinishTimeDemo (void);\nstatic int benchmark_runs;\n"));
    let demo = once(demo, &("	static int benchmark_runs = 0;\n", ""));

    // the engine's own code around it, the same for both
    let (common, info, crc, cl_main, protocol) = (read("common.c"), read("com_infostring.c"), read("com_crc16.c"), read("cl_main.c"), read("protocol.c"));
    let mut support = String::from("\n#undef XRS_RUST\n#define Sys_Printf(...)\n#undef snprintf\n#undef vsnprintf\n");
    support += "int vsnprintf(char *s, size_t n, const char *f, va_list a);\nint snprintf(char *s, size_t n, const char *f, ...);\n";
    for f in ["void SZ_Clear (", "unsigned char *SZ_GetSpace (", "void SZ_Write (", "char *va(", "int dpsnprintf (", "int dpvsnprintf (", "char *dp_ustr2stp(", "size_t dp__strlcpy(", "size_t dp__strlcat("] {
        support += &function(&common, f);
    }
    support += &function(&cl_main, "void CL_ExpandEntities(");
    let i = protocol.find("struct protocolversioninfo_s").unwrap();
    support += &protocol[i..protocol.find("void Protocol_Names(").unwrap()];
    support += &info[info.find("size_t InfoString_GetValue(").unwrap()..];
    support += crc.split_once("#include \"darkplaces.h\"\n").unwrap().1;
    support += read("com_msg.c").split_once("#include \"quakedef.h\"\n").unwrap().1;

    for (prefix, name, xrs) in [("clpref_", "xrs_c_clpref", false), ("clpxrs_", "xrs_c_clpxrs", true)] {
        let mut c = String::from("#include <stdlib.h>\n#include <string.h>\n#include <math.h>\n#include <stdio.h>\n");
        if xrs {
            c += "#define XRS_RUST\n";
        }
        let all = format!("{parse}\n{demo}\n{support}\n{harness}");
        let mut names: std::collections::BTreeSet<&str> = NAMES.split_whitespace().collect();
        for n in all.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')) {
            let capitals = !n.contains(|ch: char| ch.is_ascii_lowercase());
            if PREFIXES.iter().any(|p| n.starts_with(p)) && !MACROS.contains(&n) && !capitals {
                names.insert(n);
            }
        }
        for n in &names {
            c += &format!("#define {n} {prefix}{n}\n");
        }
        c += "#include \"quakedef.h\"\nextern int fake_rand(void);\n#define rand() fake_rand()\n";
        // in other files of the engine: inlined here, the C would look faster than it is
        for f in ["MSG_ReadString", "MSG_ReadString_len", "MSG_ReadCoord", "MSG_ReadVector", "MSG_ReadAngle", "MSG_ReadBytes", "MSG_BeginReading", "SZ_Clear", "SZ_Write", "CRC_Block", "BuffLittleLong", "BuffLittleFloat", "BuffLittleShort", "CL_WriteDemoMessage", "CL_ParseServerMessage"] {
            c += &format!("extern __typeof__({f}) {f} __attribute__((noinline));\n");
        }
        c += &all;
        // Rust calls rand() under this name
        c += &format!("\nint {prefix}rand(void) {{ return fake_rand(); }}\n");
        compile_engine_c(engine, out, name, &c);
    }
}
