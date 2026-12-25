// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/progs_diff.rs and prvm_diff.rs: the whole of prvm_edict.c and prvm_exec.c, twice, with
// progs_harness.c and prvm_harness.c behind them. The first
// (prefix Cprogs_) is the original, the second (Rprogs_) has XRS_RUST defined, so the test also covers the wrappers
// that call the Rust and raise its errors. What the file needs of common.c and com_msg.c is the original in both.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

/// what prvm_edict.c and prvm_exec.c export
const EXPORTS: &str = "\
    PRVM_AllocationOrigin PRVM_AllocString prvm_backtraceforwarnings prvm_badvalue PRVM_Breakpoint \
    prvm_breakpointdump PRVM_ChangeEngineString prvm_coverage PRVM_ED_Alloc PRVM_ED_CallPostspawnFunction \
    PRVM_ED_CallPrespawnFunction PRVM_ED_CallSpawnFunction PRVM_ED_CanAlloc PRVM_ED_ClearEdict \
    PRVM_ED_FieldAtOfs PRVM_ED_FindField PRVM_ED_FindFieldOffset PRVM_ED_FindFunction PRVM_ED_FindFunctionOffset \
    PRVM_ED_FindGlobal PRVM_ED_FindGlobalEval PRVM_ED_FindGlobalOffset PRVM_ED_Free PRVM_EDICT_NUM_ERROR \
    PRVM_ED_LoadFromFile PRVM_ED_ParseEdict PRVM_ED_ParseEpair PRVM_ED_ParseGlobals PRVM_ED_Print \
    PRVM_ED_PrintEdicts_f PRVM_ED_PrintNum PRVM_ED_Write PRVM_ED_WriteGlobals prvm_errordump PRVM_FreeString \
    PRVM_FriendlyProgFromString prvm_gameplayfix_div0is0 PRVM_GarbageCollection prvm_garbagecollection_enable \
    prvm_garbagecollection_notify prvm_garbagecollection_scan_limit prvm_garbagecollection_strings \
    PRVM_GetString PRVM_GlobalString PRVM_GlobalStringNoContents PRVM_Init prvm_language prvm_leaktest \
    PRVM_LeakTest prvm_leaktest_follow_targetname prvm_leaktest_ignore_classnames PRVM_MEM_IncreaseEdicts \
    PRVM_ProgFromString PRVM_Prog_Init prvm_prog_list PRVM_Prog_Load PRVM_Prog_Reset \
    prvm_reuseedicts_neverinsameframe prvm_reuseedicts_startuptime prvm_runawaycheck PRVM_SetEngineString \
    PRVM_SetTempString prvm_statementprofiling prvm_stringdebug prvm_timeprofiling prvm_traceqc prvm_type_size \
    PRVM_UglyValueString PRVM_Watchpoint sv_entfields_noescapes \
    CLVM_ExecuteProgram MVM_ExecuteProgram SVVM_ExecuteProgram PRVM_Crash PRVM_ExplicitCoverageEvent \
    PRVM_PrintFunctionStatements PRVM_Profile PRVM_StackTrace \
";
/// what it takes from the rest of the engine, except the console log shared by all tests
const IMPORTS: &str = "\
    BuffLittleLong BuffLittleShort cl Cmd_AddCommand COM_ParseToken_Console COM_ParseToken_Simple com_token \
    com_token_len Con_Print CRC_Block Crypto_LoadKeys csqc_progname Cvar_FindVar Cvar_Get Cvar_Readonly \
    Cvar_RegisterVariable developer developer_entityparsing developer_insane dpsnprintf dpvsnprintf dp__strlcat \
    dp__strlcpy FS_Close FS_LoadFile FS_OpenRealFile FS_Print FS_Printf FS_Write FS_StripExtension host \
    Host_LockSession matchpattern _Mem_Alloc Mem_ExpandableArray_IndexRange Mem_ExpandableArray_NewArray \
    Mem_ExpandableArray_RecordAtIndex _Mem_Free _Mem_FreePool PRVM_CallProfile_f PRVM_ChildProfile_f \
    PRVM_FieldOrder_Apply PRVM_FieldOrder_Free PRVM_FieldOrder_Init PRVM_Init_Exec PRVM_Native_Free \
    PRVM_Native_Init PRVM_Native_Load PRVM_PrintFunction_f PRVM_PrintState PRVM_Profile_f PRVM_ShortStackTrace \
    sv SV_LinkEdict SV_Savegame_to Sys_CheckParm Sys_DirtyTime Sys_Print tempmempool va vm_m_extensions \
    vm_sv_extensions VM_Warning dp_stpecpy PRVM_Native_Execute SV_FlushBroadcastMessages matchpattern_with_separator \
";

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let edict = read("prvm_edict.c");
    let exec = read("prvm_exec.c");
    let match_ = read("filematch.c");
    let common = read("common.c");
    let msg = read("com_msg.c");
    let crc = read("com_crc16.c");
    for f in ["progsvm.h", "pr_comp.h", "prvm_offsets.h", "prvm_execprogram.h"] {
        read(f);
    }
    let harness = ["progs_harness.c", "prvm_harness.c"].map(|f| {
        let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("difftest").join(f);
        println!("cargo:rerun-if-changed={}", f.display());
        std::fs::read_to_string(f).unwrap()
    });

    for (prefix, name, rust) in [("Cprogs_", "xrs_c_progs", false), ("Rprogs_", "xrs_r_progs", true)] {
        let mut c = String::new();
        if rust {
            c += "#define XRS_RUST\n";
        }
        for n in EXPORTS.split_whitespace().chain(IMPORTS.split_whitespace()) {
            c += &format!("#define {n} {prefix}{n}\n");
        }
        c += &format!("#define P(x) {prefix}t_##x\n");
        // for an entity number over the limit, PRVM_ED_ParseEpair does this for ever; now it gets to the error behind it
        let endless = "while (i >= prog->max_edicts)";
        assert!(edict.matches(endless).count() == 1);
        // PRVM_Fields_f looks at the character before the last one of every name: before the string for shorter names
        let short = "if (name[strlen(name)-2] == '_')";
        assert!(edict.matches(short).count() == 2);
        c += &if rust {
            edict.clone()
        } else {
            edict.replace(endless, "while (i >= prog->max_edicts && prog->max_edicts < prog->limit_edicts)").replace(short, "if (strlen(name) > 1 && name[strlen(name)-2] == '_')")
        };
        c += &exec;
        c += "\n#undef vsnprintf\n#undef snprintf\nchar com_token[MAX_INPUTLINE];\nunsigned com_token_len;\n";
        for f in ["int BuffLittleLong (", "short BuffLittleShort ("] {
            c += &function(&msg, f);
        }
        c += &function(&common, "int dpvsnprintf (");
        c += &function(&common, "int dpsnprintf (");
        // without the caller's line number: its length changes where the long message is cut
        c += &function(&common, "size_t dp__strlcpy(char *dst").replace("%s:%u: src", "%s: src").replace("func, line, ", "func, ");
        c += &function(&common, "size_t dp__strlcat(char *dst");
        c += &function(&common, "char *va(");
        c += &function(&common, "char *dp_stpecpy(");
        c += &function(&match_, "int matchpattern_with_separator(");
        c += &function(&match_, "int matchpattern(");
        if rust {
            c += "qbool xrs_com_parsetoken_simple(const char **datapointer, qbool returnnewline, qbool parsebackslash, qbool parsecomments, char *token, unsigned *token_len);\n\
                  qbool xrs_com_parsetoken_console(const char **datapointer, char *token, unsigned *token_len);\n\
                  qbool COM_ParseToken_Simple(const char **p, qbool n, qbool b, qbool c) { return xrs_com_parsetoken_simple(p, n, b, c, com_token, &com_token_len); }\n\
                  qbool COM_ParseToken_Console(const char **p) { return xrs_com_parsetoken_console(p, com_token, &com_token_len); }\n";
        } else {
            c += &function(&common, "qbool COM_ParseToken_Simple(");
            c += &function(&common, "qbool COM_ParseToken_Console(");
        }
        c += &span(&crc, "#define CRC_INIT_VALUE", "#define CRC_XOR_VALUE\t0x0000\n");
        c += &span(&crc, "static const u16 crctable[256] =", "};\n");
        c += &function(&crc, "unsigned short CRC_Block(");
        c += &harness.concat();
        compile_engine_c(engine, out, name, &c);
    }
}
