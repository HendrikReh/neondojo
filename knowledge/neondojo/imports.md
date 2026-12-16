---
type: Reference
title: "Match imports and recovery"
description: "Distinguish accepted formats, identical files, duplicate play records and recovered moves."
tags: [neondojo, import, sgf, mat, xg, bgf, ogxm]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: library
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/library.md#import-formats"
    title: "Match library, positions and player profiles"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: import
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/import/format.rs"
    title: "MatchFormat and file conversion"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T16:02:36Z"
  - id: arch
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/architecture.md#how-matches-and-positions-are-stored"
    title: "Desktop architecture and library storage"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T16:02:36Z"
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md"
    title: "Analysis scope, source selection and evidence"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
---

NeonDojo accepts MAT, plain MAT transcripts in `.txt`, SGF, XG2, supported BGBlitz BGF and HedgeHog OGXM v2. The importer maps six extensions to five stored formats. A file can be at most 16 MiB. SHA-256 deduplication applies within the destination database.[^library][^import]

# Follow the recording

Conversion produces canonical SGF and warnings. Replay prepares metadata, [positions](positions.md), a played-record fingerprint and available imported evaluations. The [writer](library.md) checks the destination and file hash again, then commits the original bytes, SGF, warnings and normalized records together. The fingerprint lets the library compare played records even when the files differ.[^arch][^import]

# Investigate a gap

Look in **Analysis → Notes** for read-only import notes. A recoverable MAT error can cut a game short while retaining later games. An XG-marked illegal move can resume at the stored post-move board without adding a decision for that move. Check [coverage](analysis.md) before using the match in statistics.[^library][^analysis]

[NeonDojo](index.md) · [All topics](../index.md)

[^library]: NeonDojo · [Match library, positions and player profiles](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/library.md#import-formats) · `docs/reference/library.md`
[^import]: NeonDojo · [MatchFormat and file conversion](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/import/format.rs) · `backend/src/import/format.rs`
[^arch]: NeonDojo · [Desktop architecture and library storage](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/architecture.md#how-matches-and-positions-are-stored) · `docs/development/architecture.md`
[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md) · `docs/reference/analysis.md`
