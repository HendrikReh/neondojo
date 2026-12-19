// SPDX-License-Identifier: MPL-2.0
use std::env;
use std::path::{Path, PathBuf};

fn rerun_if_changed(path: &Path) {
    println!("cargo:rerun-if-changed={}", path.display());
}

fn find_neongammon_repo(workspace_root: &Path) -> PathBuf {
    println!("cargo:rerun-if-env-changed=NEONDOJO_NEONGAMMON_SRC");
    if let Some(dir) = env::var_os("NEONDOJO_NEONGAMMON_SRC") {
        let path = PathBuf::from(dir);
        if path.join("cpp/include/bgbot/direct_cubeful.h").is_file() {
            return path;
        }
        panic!(
            "NEONDOJO_NEONGAMMON_SRC={} does not contain cpp/include/bgbot/direct_cubeful.h",
            path.display()
        );
    }

    let parent = workspace_root
        .parent()
        .expect("workspace root must have a parent directory");
    for candidate in ["neongammon", "bgsage"] {
        let path = parent.join(candidate);
        if path.join("cpp/include/bgbot/direct_cubeful.h").is_file() {
            return path;
        }
    }

    panic!(
        "NeonGammon v6.0.0 source checkout not found. Place HendrikReh/neongammon at \
         ../neongammon or ../bgsage (pinned in tools/neongammon/revision), or set \
         NEONDOJO_NEONGAMMON_SRC."
    );
}

fn main() {
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("crates/neongammon-engine must live two levels under workspace root");

    let revision_file = workspace_root.join("tools/neongammon/revision");
    if revision_file.is_file() {
        rerun_if_changed(&revision_file);
    }

    let ng_root = find_neongammon_repo(workspace_root);
    let cpp_root = ng_root.join("cpp");
    let include_dir = cpp_root.join("include");
    let src_dir = cpp_root.join("src");
    let shim_src = manifest_dir.join("cpp_shim/stage13_ffi.cpp");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    let headers = [
        "bgbot/bearoff.h",
        "bgbot/board.h",
        "bgbot/cube.h",
        "bgbot/dcfn_v6_features.h",
        "bgbot/dcfn_v6_routed.h",
        "bgbot/direct_cubeful.h",
        "bgbot/encoding.h",
        "bgbot/game_plan.h",
        "bgbot/match_equity.h",
        "bgbot/moves.h",
        "bgbot/multipy.h",
        "bgbot/neural_net.h",
        "bgbot/pubeval.h",
        "bgbot/rollout.h",
        "bgbot/strategy.h",
        "bgbot/types.h",
    ];
    for header in headers {
        rerun_if_changed(&include_dir.join(header));
    }

    let cpp_sources = [
        "board.cpp",
        "moves.cpp",
        "cube.cpp",
        "match_equity.cpp",
        "encoding.cpp",
        "game_plan.cpp",
        "neural_net_routing.cpp",
        "neural_net_kernels.cpp",
        "neural_net_io.cpp",
        "pubeval.cpp",
        "multipy.cpp",
        "rollout_dice.cpp",
        "bearoff_db.cpp",
        "strategy.cpp",
    ];

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .include(&include_dir)
        .opt_level(3)
        .flag("-std=c++17")
        .flag("-funsafe-math-optimizations")
        .flag("-fno-math-errno")
        .flag("-funroll-loops")
        .flag("-fno-rtti")
        .flag("-fvisibility=hidden")
        .warnings(false);

    // Apple Silicon M2+ (ARMv8.6-A): fp16 vector arithmetic, dotprod, and i8mm
    // (vusdotq_s32 / vusmmlaq_s32) for Stage 13 DCFN v6.3 INT8+FP16 kernels.
    // Apple M1 (ARMv8.5-A) lacks i8mm and is guarded at runtime before calling FFI.
    if target_os == "macos" && target_arch == "aarch64" {
        build.flag("-march=armv8.6-a+fp16+dotprod+i8mm");
        if env::var_os("MACOSX_DEPLOYMENT_TARGET").is_none() {
            build.flag("-mmacosx-version-min=11.0");
        }
    }

    for src in cpp_sources {
        let path = src_dir.join(src);
        rerun_if_changed(&path);
        build.file(path);
    }
    rerun_if_changed(&shim_src);
    build.file(&shim_src);
    rerun_if_changed(&manifest_dir.join("build.rs"));

    build.compile("neongammon_stage13_cpp");
}
