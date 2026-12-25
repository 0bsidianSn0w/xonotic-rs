// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// for tests/net_diff.rs: the whole of lhnet.c, crypto.c and hmac.c, twice: cryptref_* is the original C (no XRS_RUST),
// cryptxrs_* the same files with XRS_RUST, which call the port. Both get the engine and the stand-ins for the
// libraries d0_blind_id and d0_rijndael of crypto_harness.c, which do no cryptography.
use crate::difftest::{compile_engine_c, function};
use std::path::Path;

const NAMES: &str = "CRC_Block mdfour BuffBigLong BuffLittleLong StoreBigLong StoreLittleLong cls sv svs host sessionid fs_userdir fs_basedir tempmempool zonemempool challenges net_fakelag net_sourceaddresscheck developer_networking \
    sv_public crypto_developer crypto_aeslevel crypto_servercpupercent crypto_servercpumaxtime crypto_servercpudebug \
    crypto_keyfp_recommended_length lhnet_socketlist sha256 hmac va dpsnprintf dpvsnprintf dp__strlcpy dp__strlcat base64_encode fake_time \
    qd0_rijndael_setup_encrypt qd0_rijndael_setup_decrypt qd0_rijndael_encrypt qd0_rijndael_decrypt \
    xrs_crypto xrs_crypto_available xrs_crypto_hmac xrs_crypto_rijndael xrs_d0_new xrs_d0_free xrs_d0_copy xrs_d0_start xrs_d0_challenge \
    xrs_d0_response xrs_d0_verify xrs_d0_fingerprint xrs_d0_sessionkey xrs_lhnet_resolve _Mem_Alloc _Mem_Free _Mem_AllocPool _Mem_FreePool \
    _Thread_CreateMutex _Thread_DestroyMutex _Thread_LockMutex _Thread_UnlockMutex Thread_HasThreads \
    crypt_log_take crypt_fuzz_handshake crypt_fuzz_hostkeys crypt_fuzz_packets crypt_fuzz_loopback crypt_socket crypt_bench_setup crypt_bench_packet crypt_bench_loopback";
const PREFIXES: [&str; 13] = ["LHNETADDRESS_", "LHNET_", "Con_", "Crypto_", "Com_", "COM_", "InfoString_", "Sys_", "Cmd_", "Cvar_", "Host_", "FS_", "Curl_"];
const MACROS: [&str; 1] = ["COM_Parse"];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let harness = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest/crypto_harness.c");
    println!("cargo:rerun-if-changed={}", harness.display());
    let harness = std::fs::read_to_string(harness).unwrap();
    let (lhnet, crypto, hmac, common, info) = (read("lhnet.c"), read("crypto.c"), read("hmac.c"), read("common.c"), read("com_infostring.c"));
    let (crc, msg) = (read("com_crc16.c"), read("com_msg.c"));
    for f in ["lhnet.h", "crypto.h", "common.h", "netconn.h"] {
        read(f);
    }
    let once = |s: String, a: &str, b: &str| {
        assert_eq!(s.matches(a).count(), 1, "{a}");
        s.replace(a, b)
    };
    // Where the original is undefined:
    // - a server's messages 1, 3 and 5 without a handshake: a null pointer. As if there was one that waits for nothing.
    let crypto = once(crypto, "			return Crypto_ClientError(data_out, len_out, \"d0pk\\\\ message without attachment\");\n",
        "			return Crypto_ClientError(data_out, len_out, \"d0pk\\\\ message without attachment\");\n		if(!strcmp(cnt, \"1\") || !strcmp(cnt, \"3\") || !strcmp(cnt, \"5\"))\n		{\n			MAKE_CDATA;\n		}\n");
    // - the length of an extension behind a challenge: 4 + v wraps around for lengths near 2^32, as they are sign extended
    let crypto = once(crypto, "					if(len_in >= 4 + v)\n", "					if(len_in >= 4 && len_in - 4 >= v)\n");

    // no names are looked up
    let lhnet = lhnet.replace("#ifdef STANDALONETEST\nint main(", "#if 0\nint main(");
    let mut body = String::from(
        "static int fake_getaddrinfo(const char *name, const char *port, const struct addrinfo *hints, struct addrinfo **out) { return -1; }\n\
         #define getaddrinfo fake_getaddrinfo\n#define freeaddrinfo(x)\n",
    );
    body += &lhnet;
    body += &hmac;
    // (a C library's rand is not used here, a stand-in library is loaded)
    body += &crypto;

    let mut support = String::from("\n#ifdef XRS_RUST\n#define HARNESS_XRS\n#endif\n#undef XRS_RUST\n#undef snprintf\n#undef vsnprintf\n");
    support += "int vsnprintf(char *s, size_t n, const char *f, va_list a);\nint snprintf(char *s, size_t n, const char *f, ...);\n";
    let i = common.find("#ifndef XRS_RUST\nstatic const char base64[]").unwrap();
    support += &common[i..common.find("size_t base64_encode(").unwrap()];
    for f in ["size_t base64_encode(", "char *va(", "int dpsnprintf (", "int dpvsnprintf (", "size_t dp__strlcpy(", "size_t dp__strlcat("] {
        support += &function(&common, f);
    }
    let i = crc.find("static const u16 crctable[256]").unwrap();
    support += "#define CRC_INIT_VALUE 0xffff\n#define CRC_XOR_VALUE 0\n";
    support += &crc[i..crc.find("unsigned short CRC_Block_CaseInsensitive(").unwrap()];
    for f in ["int BuffBigLong (", "int BuffLittleLong (", "void StoreBigLong (", "void StoreLittleLong ("] {
        support += &function(&msg, f);
    }
    support += &info[info.find("size_t InfoString_GetValue(").unwrap()..];

    for (prefix, name, xrs) in [("cryptref_", "xrs_c_cryptref", false), ("cryptxrs_", "xrs_c_cryptxrs", true)] {
        let mut c = String::from("#include <sys/socket.h>\n#include <netdb.h>\n#include <netinet/in.h>\n#include <arpa/inet.h>\n#include <net/if.h>\n#include <sys/ioctl.h>\n#include <errno.h>\n#include <unistd.h>\n#include <time.h>\n#include <stdlib.h>\n#include <string.h>\n#include <math.h>\n#include <stdio.h>\n");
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
        for n in &names {
            c += &format!("#define {n} {prefix}{n}\n");
        }
        c += "#include \"quakedef.h\"\n#include \"thread.h\"\n#include \"lhnet.h\"\n#include \"hmac.h\"\n";
        c += "extern long fake_time;\n#define time(x) fake_time\nextern cvar_t net_fakelag;\n";
        c += "extern __typeof__(hmac) hmac __attribute__((noinline));\n";
        c += &all;
        compile_engine_c(engine, out, name, &c);
    }
}
