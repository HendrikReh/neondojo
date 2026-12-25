---
type: Reference
title: "Native libraries and language bindings"
description: "Check the embedded PureTD version, saved profile compatibility, C examples and optional Python interfaces."
tags: [puretd, api, abi, rust, python]
generated: { by: "codex/gpt-6", at: "2026-12-24T17:13:11Z" }
status: stable
stale_after: "2027-03-25T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
sources:
  - id: integration
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/integration-guide.md"
    title: "Native integration and deployment guide"
    author: "human:HendrikReh"
    last_modified: "2026-12-13T15:48:36Z"
  - id: rust
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/lib.rs"
    title: "Rust search exports"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T16:05:09Z"
  - id: pybind
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-py/README.md"
    title: "Optional puretd_rs Python harness"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T11:03:10Z"
  - id: adapter
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/engines/puretd.rs"
    title: "Embedded PureTD adapter"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
  - id: capi
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/c_api/README.md"
    title: "libpuretd scope and builds"
    author: "human:HendrikReh"
    last_modified: "2026-12-09T14:11:54Z"
  - id: header
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/c_api/puretd.h#L27"
    title: "C handles and ABI contract"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:26:03Z"
  - id: ctypes
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/c_api/puretd_py.py#L61"
    title: "Python ABI checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:26:03Z"
  - id: ffi
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-sys/src/ffi.rs#L35"
    title: "Rust C declarations"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:26:03Z"
  - id: v17
    resource: "https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/CHANGELOG.md#L9-L26"
    title: "PureTD 0.1.7 release changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T15:00:14Z"
  - id: build
    resource: "https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/c_api/build.sh#L76-L100"
    title: "Shared library names and example search path"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T15:00:14Z"
  - id: pin
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/neongammon-native.md#L45"
    title: "Embedded PureTD version"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
  - id: revision
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/tools/puretd/revision"
    title: "Pinned PureTD commit"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
  - id: manifest
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/Cargo.toml#L26-L27"
    title: "Direct PureTD dependencies in NeonDojo"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
  - id: search-deps
    resource: "https://github.com/HendrikReh/puretd/blob/13028f3f9d9cc3ace8b094fe0b4c5e30e43638d2/rust/puretd-search/Cargo.toml#L7-L11"
    title: "Network and system dependencies of the search crate"
    author: "human:HendrikReh"
    last_modified: "2026-12-05T13:59:32Z"
  - id: loader
    resource: "https://github.com/HendrikReh/puretd/blob/13028f3f9d9cc3ace8b094fe0b4c5e30e43638d2/rust/puretd-search/src/expectimax/engine.rs"
    title: "Loading BGNV weights through the network crate"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T08:54:25Z"
  - id: release
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/CHANGELOG.md#L7-L42"
    title: "Release history and pending changes after NeonDojo 3.1.2"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T10:12:10Z"
  - id: releasedversion
    resource: "https://github.com/HendrikReh/neondojo/blob/dbd294e1f67b2824cd31723263998be8137053f0/docs/neongammon-native.md#L45"
    title: "Embedded PureTD version in NeonDojo 3.1.2"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T19:30:52Z"
  - id: released
    resource: "https://github.com/HendrikReh/neondojo/blob/dbd294e1f67b2824cd31723263998be8137053f0/tools/puretd/revision"
    title: "PureTD revision at the NeonDojo 3.1.2 release"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T19:30:52Z"
---

For embedding, `puretd-nn` loads model weights and `puretd-search` provides [search](search.md), match play and [rollouts](rollouts.md).[^loader][^rust] NeonDojo links `puretd-search` and `puretd-sys` directly.[^manifest][^adapter] The search crate brings in `puretd-nn`.[^search-deps] The optional PyO3 module `puretd_rs` exposes Rust capabilities for Python experiments and sits outside the core Cargo workspace.[^integration][^pybind]

# Which boundary matters?

The C API `libpuretd` handles native 0- and 1-ply checker play, money cube decisions, self-play and collection. Its `bgc_engine` includes scratch state and stays on one thread. Use the Rust path for native 2-ply search and match analysis.[^capi][^header][^rust]

At this snapshot the public C header, Python ctypes binding and `puretd-sys` FFI declarations agree on ABI **7**. A public structure or signature change requires keeping all three in sync. For an incompatible binary, compare the ABI and selected backend before investigating a [weight export](exports.md).[^header][^ctypes][^ffi]

# Which version am I running?

PureTD released 0.1.7 on 22 December 2026. Its packaged `puretd_selfplay_*` examples find the matching `libpuretd` beside the executable via `@loader_path`. Keep the pair together when moving a download.[^v17][^build]

NeonDojo 3.1.2 used PureTD 0.1.7 (`13028f3f9d9c`).[^released][^releasedversion] The subsequent source checkout pins 0.1.8 at `7157690a32a8` for both embedded crates. A 0.1.7 profile remains usable if its network and bearoff fingerprint still matches. The adapter rejects a changed fingerprint even when it accepts the saved version.[^release][^pin][^revision][^manifest][^adapter] Check [About PureTD](control-room.md) separately for the standalone checkout.

[PureTD](index.md) · [All topics](../index.md)

[^integration]: PureTD · [Native integration and deployment guide](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/integration-guide.md) · `docs/integration-guide.md`
[^rust]: PureTD · [Rust search exports](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/lib.rs) · `rust/puretd-search/src/lib.rs`
[^pybind]: PureTD · [Optional puretd_rs Python harness](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-py/README.md) · `rust/puretd-py/README.md`
[^adapter]: NeonDojo · [Embedded PureTD adapter](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/engines/puretd.rs) · `backend/src/engines/puretd.rs`
[^capi]: PureTD · [libpuretd scope and builds](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/c_api/README.md) · `c_api/README.md`
[^header]: PureTD · [C handles and ABI contract](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/c_api/puretd.h#L27) · `c_api/puretd.h`
[^ctypes]: PureTD · [Python ABI checks](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/c_api/puretd_py.py#L61) · `c_api/puretd_py.py`
[^ffi]: PureTD · [Rust C declarations](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-sys/src/ffi.rs#L35) · `rust/puretd-sys/src/ffi.rs`
[^v17]: PureTD · [PureTD 0.1.7 release changes](https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/CHANGELOG.md#L9-L26) · `CHANGELOG.md`
[^build]: PureTD · [Shared library names and example search path](https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/c_api/build.sh#L76-L100) · `c_api/build.sh`
[^pin]: NeonDojo · [Embedded PureTD version](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/neongammon-native.md#L45) · `docs/neongammon-native.md`
[^revision]: NeonDojo · [Pinned PureTD commit](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/tools/puretd/revision) · `tools/puretd/revision`
[^manifest]: NeonDojo · [Direct PureTD dependencies in NeonDojo](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/Cargo.toml#L26-L27) · `backend/Cargo.toml`
[^search-deps]: PureTD · [Network and system dependencies of the search crate](https://github.com/HendrikReh/puretd/blob/13028f3f9d9cc3ace8b094fe0b4c5e30e43638d2/rust/puretd-search/Cargo.toml#L7-L11) · `rust/puretd-search/Cargo.toml`
[^loader]: PureTD · [Loading BGNV weights through the network crate](https://github.com/HendrikReh/puretd/blob/13028f3f9d9cc3ace8b094fe0b4c5e30e43638d2/rust/puretd-search/src/expectimax/engine.rs) · `rust/puretd-search/src/expectimax/engine.rs`
[^release]: NeonDojo · [Release history and pending changes after NeonDojo 3.1.2](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/CHANGELOG.md#L7-L42) · `CHANGELOG.md`
[^releasedversion]: NeonDojo · [Embedded PureTD version in NeonDojo 3.1.2](https://github.com/HendrikReh/neondojo/blob/dbd294e1f67b2824cd31723263998be8137053f0/docs/neongammon-native.md#L45) · `docs/neongammon-native.md`
[^released]: NeonDojo · [PureTD revision at the NeonDojo 3.1.2 release](https://github.com/HendrikReh/neondojo/blob/dbd294e1f67b2824cd31723263998be8137053f0/tools/puretd/revision) · `tools/puretd/revision`
