// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/world_diff.rs. world.c is compiled whole, twice: as the original C (world_C_*) and with
// XRS_RUST as the engine's callers of the Rust (world_R_*), each with world_driver.c behind it.
use crate::difftest::compile_engine_c;
use std::path::Path;

/// what world.c and the driver define or need from the engine
const NAMES: &str = "World_Init World_Shutdown World_Start World_End World_ClearLink World_RemoveLink World_InsertLinkBefore World_PrintAreaStats \
    World_SetSize World_UnlinkAll World_UnlinkEdict World_EntitiesInBox World_LinkEdict \
    Con_Printf Con_DPrintf Collision_Init dp__strlcpy PRVM_EDICT_NUM_ERROR sv_areagrid_mingridsize developer_extra prvm_badvalue";

pub fn build(engine: &Path, out: &Path) {
    for f in ["world.c", "world.h", "progs.h", "progsvm.h", "com_list.h", "mathlib.h"] {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
    }
    let driver = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest/world_driver.c");
    println!("cargo:rerun-if-changed={}", driver.display());
    let driver = std::fs::read_to_string(driver).unwrap();
    for (side, define) in [("C", ""), ("R", "#define XRS_RUST\n")] {
        let mut c = String::from(define);
        for n in NAMES.split_whitespace() {
            c += &format!("#define {n} world_{side}_{n}\n");
        }
        c += "#include \"world.c\"\n";
        c += &format!("#define T(name) world_{side}_test_##name\n");
        c += &driver;
        compile_engine_c(engine, out, &format!("xrs_c_world_{side}"), &c);
    }
}
