// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// for tests/netchan_diff.rs: the whole of netconn.c, the address functions of lhnet.c, hmac.c and mdfour.c, twice.
// netref_* is the original C (no XRS_RUST), netxrs_* the same files with XRS_RUST, which call the port; so the C side of
// the port is tested too. Both get the engine of netchan_harness.c and the real message, token and info string code.
use crate::difftest::{compile_engine_c, function};
use std::path::Path;

/// names of netconn.c & co. that aren't caught by a prefix below
const NAMES: &str = "cl cls sv svs host host_client sys key_dest m_state gamemode cvars_all cmd_local prvm_prog_list prvm_badvalue \
    cl_rate cl_rate_burstsize developer_extra qport teamplay sv_status_privacy cl_connect_status gamenetworkfiltername com_modname \
    com_token com_token_len cl_message sv_message cl_readstring sv_readstring cl_net_extresponse cl_net_extresponse_count \
    cl_net_extresponse_last sv_net_extresponse sv_net_extresponse_count sv_net_extresponse_last cl_netport sv_netport net_address \
    net_address_ipv6 net_burstreserve net_challengefloodblockingtimeout net_connect_entnum_ofs net_connectfloodblockingtimeout \
    net_connecttimeout net_fakelag net_getstatusfloodblockingtimeout net_messagetimeout net_sourceaddresscheck net_test net_usesizelimit \
    netconn_list netconn_mempool netconn_mutex masterquerycount masterquerytime masterreplycount serverquerycount serverreplycount \
    serverlist_andmasks serverlist_cache serverlist_cachecount serverlist_dpserverquerykey serverlist_maxcachecount serverlist_ormasks \
    serverlist_querystage serverlist_sortbyfield serverlist_sortflags serverlist_viewcount serverlist_viewlist challenges hostname \
    developer_networking sv_public sv_public_rejectreason rcon_password rcon_secure rcon_secure_challengetimeout crypto_aeslevel \
    crypto_developer crypto_keyfp_recommended_length mdfour mdfour_begin mdfour_update mdfour_result hmac va dpsnprintf dpvsnprintf \
    dp__strlcpy dp_ustr2stp base64_encode matchpattern_with_separator fake_time_get fake_rand dummy \
    xrs_net xrs_net_slist_grow xrs_net_slist_category xrs_net_rcon_time_ok xrs_net_slist_clear xrs_net_lhnet_read xrs_net_lhnet_write xrs_net_load_keys \
    xrs_net_established xrs_net_build_status xrs_net_rcon_command xrs_net_rule_after xrs_lhnet_resolve _Mem_Alloc _Mem_Free _Mem_AllocPool _Thread_CreateMutex \
    _Thread_DestroyMutex _Thread_LockMutex _Thread_UnlockMutex Thread_HasThreads PRVM_EDICT_NUM_ERROR";
const PREFIXES: [&str; 23] = [
    "NetConn_", "Net_", "ServerList_", "LHNETADDRESS_", "LHNET_", "Con_", "Crypto_", "SZ_", "MSG_", "Buff", "Store", "COM_", "Com_", "InfoString_", "Sys_", "CL_", "SV_", "Cmd_", "Cvar_", "Host_", "PRVM_", "Protocol_", "net_",
];
/// macros of the engine that one of the prefixes would catch (a name in capitals only is taken for one too)
const MACROS: [&str; 8] = ["MSG_ReadChar", "MSG_ReadByte", "MSG_ReadByte_opt", "MSG_ReadShort", "MSG_ReadLong", "MSG_ReadFloat", "COM_Parse", "ServerList_GetCacheEntry"];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let harness = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest/netchan_harness.c");
    println!("cargo:rerun-if-changed={}", harness.display());
    let more = harness.with_file_name("net_harness.c");
    println!("cargo:rerun-if-changed={}", more.display());
    // (tests/net_diff.rs has the drivers of the second one)
    let harness = std::fs::read_to_string(harness).unwrap() + &std::fs::read_to_string(more).unwrap();
    let (netconn, lhnet, common, info) = (read("netconn.c"), read("lhnet.c"), read("common.c"), read("com_infostring.c"));
    for f in ["netconn.h", "lhnet.h", "common.h", "com_msg.c", "filematch.c", "hmac.c", "mdfour.c"] {
        read(f);
    }

    // Two reads of old memory, made the same for both (netchan/master.rs and infostring.rs say more): what is behind
    // a packet is zero, and the address text of a list stays what it was.
    let once = |s: String, a: &str, b: &str| {
        assert_eq!(s.matches(a).count(), 1, "{a}");
        s.replace(a, b)
    };
    let client = function(&netconn, "static int NetConn_ClientParsePacket(");
    // (not in the benchmarks, whose times would be those of the memset)
    let zeroed = once(client.clone(), "		stringbuf[length] = 0;\n", "		stringbuf[length] = 0; if (!quiet) memset(stringbuf + length, 0, sizeof(stringbuf) - length);\n");
    // the "challenge " that crypto.c puts in the packet's place is in the buffer where the connect request, with that
    // challenge at its end, is written (which reads its own start, and what is behind it)
    let zeroed = once(zeroed, "				string = senddata+4;\n", "				{ static char replaced[sizeof(senddata)]; memset(replaced, 0, sizeof(replaced)); memcpy(replaced, senddata+4, sendlength); string = replaced; }\n");
    let server = function(&netconn, "static int NetConn_ServerParsePacket(");
    // here also behind what crypto.c puts in the packet's place
    let zeroed_server = once(once(server.clone(), "		stringbuf[length] = 0;\n", "		stringbuf[length] = 0; if (!quiet) memset(stringbuf + length, 0, sizeof(stringbuf) - length);\n"), "	if (!sv.active)\n", "	if (!quiet) memset(senddata, 0, sizeof(senddata));\n	if (!sv.active)\n");
    let netconn = netconn.replace(&server, &zeroed_server);
    let netconn = once(netconn.replace(&client, &zeroed), "		char ipstring [128];\n", "		static char ipstring [128];\n");
    let netconn = netconn.replace("strtol(s, NULL, 0)", "(strtol)(s, NULL, 0)");

    let a = lhnet.find("typedef struct lhnetaddressnative_s").unwrap();
    let b = lhnet.find("#ifndef XRS_RUST\ntypedef struct lhnetpacket_s").unwrap();
    // names are looked up without the system's resolver
    let mut body = String::from(
        "static int quiet;\n\
         static struct { struct addrinfo info; struct sockaddr_storage address; } fake_info;\n\
         static int fake_getaddrinfo(const char *name, const char *port, const struct addrinfo *hints, struct addrinfo **out) {\n\
           struct sockaddr_in6 *a6 = (void *)&fake_info.address; struct sockaddr_in *a4 = (void *)&fake_info.address;\n\
           memset(&fake_info, 0, sizeof(fake_info)); fake_info.info.ai_addr = (void *)&fake_info.address;\n\
           if (inet_pton(AF_INET6, name, &a6->sin6_addr) == 1) { a6->sin6_family = AF_INET6; a6->sin6_port = htons(atoi(port)); }\n\
           else if (!strcmp(name, \"localhost\")) { a4->sin_family = AF_INET; a4->sin_port = htons(atoi(port)); a4->sin_addr.s_addr = htonl(0x7f000001); }\n\
           else return -1;\n\
           *out = &fake_info.info; return 0; }\n\
         #define getaddrinfo fake_getaddrinfo\n#define freeaddrinfo(x)\n",
    );
    body += &lhnet[a..b];
    let (hmac, mdfour) = (read("hmac.c"), read("mdfour.c"));
    body += &hmac;
    body += &mdfour;
    body += &netconn;

    // the engine's own code around it, the same for both
    let mut support = String::from("\n#ifdef XRS_RUST\n#define HARNESS_XRS\n#endif\n#undef XRS_RUST\n#define Sys_Printf(...)\n#undef snprintf\n#undef vsnprintf\n");
    support += "int vsnprintf(char *s, size_t n, const char *f, va_list a);\nint snprintf(char *s, size_t n, const char *f, ...);\n";
    for f in ["void SZ_Clear (", "unsigned char *SZ_GetSpace (", "void SZ_Write (", "char *va(", "int dpsnprintf (", "int dpvsnprintf (", "char *dp_ustr2stp(", "size_t dp__strlcpy(", "size_t COM_StringDecolorize(", "qbool COM_ParseToken_Console(", "size_t base64_encode("] {
        if f.starts_with("size_t base64") {
            // (its helpers end with the #endif of a block for the original only)
            let i = common.find("#ifndef XRS_RUST\nstatic const char base64[]").unwrap();
            support += &common[i..common.find(f).unwrap()];
        }
        support += &function(&common, f);
    }
    support += "#define snprintf_restore\n";
    support += &function(&read("filematch.c"), "int matchpattern_with_separator(");
    support += &info[info.find("size_t InfoString_GetValue(").unwrap()..];
    support += read("com_msg.c").split_once("#include \"quakedef.h\"\n").unwrap().1;

    for (prefix, name, xrs) in [("netref_", "xrs_c_netref", false), ("netxrs_", "xrs_c_netxrs", true)] {
        let mut c = String::from("#include <sys/socket.h>\n#include <netdb.h>\n#include <netinet/in.h>\n#include <arpa/inet.h>\n#include <net/if.h>\n#include <time.h>\n#include <stdlib.h>\n#include <string.h>\n#include <math.h>\n#include <stdio.h>\n");
        if xrs {
            c += "#define XRS_RUST\n";
        }
        let all = format!("{body}\n{support}\n{harness}");
        let mut names: std::collections::BTreeSet<&str> = NAMES.split_whitespace().collect();
        for n in all.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')) {
            let capitals = !n.contains(|ch: char| ch.is_ascii_lowercase());
            if PREFIXES.iter().any(|p| n.starts_with(p)) && !MACROS.contains(&n) && !capitals {
                names.insert(n);
            }
        }
        names.insert("MR_GetServerListEntryCategory");
        for n in &names {
            c += &format!("#define {n} {prefix}{n}\n");
        }
        c += "#include \"quakedef.h\"\n#include \"thread.h\"\n#include \"lhnet.h\"\n#include \"hmac.h\"\n#include \"mdfour.h\"\n#include \"menu.h\"\n#include \"cl_parse.h\"\n";
        c += "extern long fake_time_get(void);\nextern int fake_rand(void);\n#define time(x) fake_time_get()\n#define rand() fake_rand()\n";
        c += "extern cvar_t net_fakelag;\nextern char com_token[MAX_INPUTLINE];\n";
        // in other files of the engine: inlined here, the C would look faster than it is
        for f in ["Crypto_EncryptPacket", "Crypto_DecryptPacket", "LHNET_Write", "SZ_Clear", "SZ_Write", "MSG_BeginReading"] {
            c += &format!("extern __typeof__({f}) {f} __attribute__((noinline));\n");
        }
        c += &all;
        // Rust calls rand() under this name
        c += &format!("\nint {prefix}rand(void) {{ return fake_rand(); }}\n");
        compile_engine_c(engine, out, name, &c);
    }
}
