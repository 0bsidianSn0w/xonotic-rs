//! xonotic-rs: Rust replacements for subsystems of the DarkPlaces engine, linked into the engine as one static
//! library (two Rust static libraries can't be linked into one binary: each carries its own std).
//!
//! Each module replaces one C subsystem and exports the same C functions under the same names, with
//! `#[repr(C)]` mirrors of the C structs it touches (layouts checked by static asserts on both sides).
//! Every port is exact: same results bit for bit, same order of floating point operations (SSE, no FMA), checked
//! by differential tests against the original C (tests/) and by the engine gates (tools/).

pub mod bih;
pub mod bihtrace;
pub mod brushbuild;
pub mod clip;
pub mod cltrace;
pub mod collision;
pub mod matrix;
pub mod mesh;
/// C types and functions of the engine (tools/bindgen.sh)
pub mod sys;
pub mod tracecache;
pub mod utf8;
pub mod vis;

// native QuakeC (its extern "C" API is part of this library)
pub use qcjit;
