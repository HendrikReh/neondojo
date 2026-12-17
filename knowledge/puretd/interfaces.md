---
type: Reference
title: "Native libraries and language bindings"
description: "Choose among libpuretd, the Rust crates, ctypes and the optional Python benchmarking extension."
tags: [puretd, api, abi, rust, python]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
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
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/puretd.rs"
    title: "Embedded PureTD adapter"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T19:06:26Z"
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
---

For embedding, `puretd-nn` loads model weights and `puretd-search` provides [search](search.md), match play and [rollouts](rollouts.md). NeonDojo consumes the Rust crates directly. The optional PyO3 module `puretd_rs` exposes Rust capabilities for Python experiments and sits outside the core Cargo workspace.[^integration][^rust][^pybind][^adapter]

# Which boundary matters?

The C API `libpuretd` handles native 0- and 1-ply checker play, money cube decisions, self-play and collection. Its `bgc_engine` includes scratch state and stays on one thread. Use the Rust path for native 2-ply search and match analysis.[^capi][^header][^rust]

At this snapshot the public C header, Python ctypes binding and `puretd-sys` FFI declarations agree on ABI **7**. A public structure or signature change requires keeping all three in sync. For an incompatible binary, compare the ABI and selected backend before investigating a [weight export](exports.md).[^header][^ctypes][^ffi]

[PureTD](index.md) · [All topics](../index.md)

[^integration]: PureTD · [Native integration and deployment guide](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/integration-guide.md) · `docs/integration-guide.md`
[^rust]: PureTD · [Rust search exports](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/lib.rs) · `rust/puretd-search/src/lib.rs`
[^pybind]: PureTD · [Optional puretd_rs Python harness](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-py/README.md) · `rust/puretd-py/README.md`
[^adapter]: NeonDojo · [Embedded PureTD adapter](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/puretd.rs) · `backend/src/engines/puretd.rs`
[^capi]: PureTD · [libpuretd scope and builds](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/c_api/README.md) · `c_api/README.md`
[^header]: PureTD · [C handles and ABI contract](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/c_api/puretd.h#L27) · `c_api/puretd.h`
[^ctypes]: PureTD · [Python ABI checks](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/c_api/puretd_py.py#L61) · `c_api/puretd_py.py`
[^ffi]: PureTD · [Rust C declarations](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-sys/src/ffi.rs#L35) · `rust/puretd-sys/src/ffi.rs`
