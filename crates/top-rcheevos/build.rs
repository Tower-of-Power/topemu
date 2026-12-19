// SPDX-License-Identifier: MPL-2.0
//! Build script compiling vendored MIT `RetroAchievements/rcheevos` v12.5.0
//! (commit `1433173220a7eaede6a9ed7a18e94117be1821e0`) as a static C library.

fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    let mut build = cc::Build::new();

    build
        .include("vendor/rcheevos/include")
        .include("vendor/rcheevos/src")
        // Minimal clean-room shim providing retro_memory_map /
        // retro_memory_descriptor and RETRO_MEMORY_* constants for rc_libretro.c.
        .include("include")
        .define("RC_STATIC", None)
        .define("RC_CLIENT_SUPPORTS_HASH", None)
        .define("RC_HASH_NO_ENCRYPTED", None)
        .warnings(false);

    if target.contains("msvc") {
        build.define("_CRT_SECURE_NO_WARNINGS", None);
    }

    // Explicitly list the 30 compiled sources.
    // Excluded (4 files):
    // - src/rc_client_external.c      (guarded by RC_CLIENT_SUPPORTS_EXTERNAL)
    // - src/rc_client_raintegration.c (guarded by RC_CLIENT_SUPPORTS_RAINTEGRATION)
    // - src/rhash/hash_encrypted.c    (excluded by RC_HASH_NO_ENCRYPTED)
    // - src/rhash/aes.c               (only used by hash_encrypted.c)
    let sources = [
        // Core client, compat, libretro helpers, utilities, version
        "vendor/rcheevos/src/rc_client.c",
        "vendor/rcheevos/src/rc_compat.c",
        "vendor/rcheevos/src/rc_libretro.c",
        "vendor/rcheevos/src/rc_util.c",
        "vendor/rcheevos/src/rc_version.c",
        // RetroAchievements HTTP API request/response builders
        "vendor/rcheevos/src/rapi/rc_api_common.c",
        "vendor/rcheevos/src/rapi/rc_api_editor.c",
        "vendor/rcheevos/src/rapi/rc_api_info.c",
        "vendor/rcheevos/src/rapi/rc_api_runtime.c",
        "vendor/rcheevos/src/rapi/rc_api_user.c",
        // Achievement runtime & console metadata
        "vendor/rcheevos/src/rcheevos/alloc.c",
        "vendor/rcheevos/src/rcheevos/condition.c",
        "vendor/rcheevos/src/rcheevos/condset.c",
        "vendor/rcheevos/src/rcheevos/consoleinfo.c",
        "vendor/rcheevos/src/rcheevos/format.c",
        "vendor/rcheevos/src/rcheevos/lboard.c",
        "vendor/rcheevos/src/rcheevos/memref.c",
        "vendor/rcheevos/src/rcheevos/operand.c",
        "vendor/rcheevos/src/rcheevos/rc_validate.c",
        "vendor/rcheevos/src/rcheevos/richpresence.c",
        "vendor/rcheevos/src/rcheevos/runtime.c",
        "vendor/rcheevos/src/rcheevos/runtime_progress.c",
        "vendor/rcheevos/src/rcheevos/trigger.c",
        "vendor/rcheevos/src/rcheevos/value.c",
        // Content hashing (encrypted 3DS path excluded via RC_HASH_NO_ENCRYPTED)
        "vendor/rcheevos/src/rhash/cdreader.c",
        "vendor/rcheevos/src/rhash/hash.c",
        "vendor/rcheevos/src/rhash/hash_disc.c",
        "vendor/rcheevos/src/rhash/hash_rom.c",
        "vendor/rcheevos/src/rhash/hash_zip.c",
        "vendor/rcheevos/src/rhash/md5.c",
    ];

    for source in sources {
        build.file(source);
    }

    build.compile("rcheevos");

    if target.contains("linux") {
        // value.c uses fmod from libm; rc_compat.c uses pthread mutexes.
        println!("cargo:rustc-link-lib=m");
        println!("cargo:rustc-link-lib=pthread");
    } else if target.contains("android") {
        println!("cargo:rustc-link-lib=m");
    }

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=include/libretro.h");
    println!("cargo:rerun-if-changed=vendor/rcheevos");
}
