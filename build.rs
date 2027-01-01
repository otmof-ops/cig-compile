// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! The static x86_64 builds of `cigcompile`, `cig-cherry` and `cig-runtime`
//! take `memcpy` and `memmove` from cig-script's `cig-copy`, as `cig`'s own
//! does: musl's are the string instruction, which costs tens of cycles to
//! start however little it copies. Each names them at its root
//! (`cig_copy::take!`), and the linker is told here to wrap the two names.
//! `memcmp` and `bcmp` go the same way in every static build
//! (`cig_copy::take_compare!`): musl compares two texts a byte at a time.
//!
//! And the unwinder says nothing beside what a crash has to say
//! (`cigscript::unwinds_quietly!`).
//!
//! And all three begin where `cig` does (`cigscript::begins_at_once!`): every program
//! is made of `cig-runtime` and pays for its start, and a script's first run starts
//! `cig-cherry`.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let cfg = |name: &str| std::env::var(name).unwrap_or_default();
    if cfg("CARGO_CFG_TARGET_ENV") == "musl" {
        for name in ["memcmp", "bcmp"] {
            println!("cargo:rustc-link-arg-bins=-Wl,--wrap={name}");
        }
        // 32-bit ARM unwinds in a way of its own.
        if cfg("CARGO_CFG_TARGET_POINTER_WIDTH") == "64" {
            println!("cargo:rustc-link-arg-bins=-Wl,--wrap=_Unwind_GetLanguageSpecificData");
        }
    }
    if cfg("CARGO_CFG_TARGET_ARCH") == "x86_64" && cfg("CARGO_CFG_TARGET_ENV") == "musl" {
        for name in ["memcpy", "memmove"] {
            println!("cargo:rustc-link-arg-bins=-Wl,--wrap={name}");
        }
        for flag in ["--entry=cig_entry", "-z,pack-relative-relocs"] {
            println!("cargo:rustc-link-arg-bins=-Wl,{flag}");
        }
    }
}
