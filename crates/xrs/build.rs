// With the difftest feature, compiles the engine's original C for the subsystems this crate replaces, with the
// exported functions renamed C_*, so tests/ can run both on the same input. Never part of the engine build.
fn main() {
    #[cfg(feature = "difftest")]
    {
        let engine = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../engine");
        println!("cargo:rerun-if-changed={}", engine.join("bih.c").display());
        cc::Build::new()
            .file(engine.join("bih.c"))
            .define("BIH_Build", "C_BIH_Build")
            .define("BIH_GetTriangleListForBox", "C_BIH_GetTriangleListForBox")
            .flag("-ffp-contract=off")
            .opt_level(2)
            .compile("xrs_c_reference");
    }
}
