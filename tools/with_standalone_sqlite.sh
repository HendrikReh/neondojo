#!/usr/bin/env bash
# Link the main workspace's SQLite C bindings to the pinned SQLite archive used by the packaged app.
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
target="$root/target/local-desktop/standalone-engine"
archive_dir=$(
    cargo build --locked --release --manifest-path "$root/tools/sqlite-native/Cargo.toml" \
        --target-dir "$target" -p libsqlite3-sys --message-format=json |
    python3 -c '
import json, sys
from pathlib import Path
for line in sys.stdin:
    event = json.loads(line)
    if event["reason"] == "build-script-executed" and "static=sqlite3" in event["linked_libs"]:
        directory = Path(event["out_dir"])
        if (directory / "libsqlite3.a").is_file():
            print(directory)
            break
else:
    sys.exit("Pinned SQLite native archive missing")
for line in sys.stdin:
    pass'
)
# libsqlite3-sys supports linking an existing archive. Skip the host pkg-config registry.
export SQLITE3_LIB_DIR="$archive_dir" SQLITE3_STATIC=1 SQLITE3_NO_PKG_CONFIG=1 LIBSQLITE3_SYS_USE_PKG_CONFIG=1
exec "$@"
