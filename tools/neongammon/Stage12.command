#!/bin/bash
# Open the local test build with a separate library and macOS settings directory.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd -P)
app="$root/target/local-desktop/NeonDojo.app/Contents/MacOS/neondojo-desktop"
if [[ ! -x "$app" ]]; then
    echo "Build NeonDojo with tools/build_local_desktop.sh --locked first." >&2
    exit 1
fi
trial="$root/target/stage12/preview"
mkdir -p "$trial"
cd "$trial"
unset NEONDOJO_NEONGAMMON_ASSETS NEONDOJO_PURETD_HOME
export HOME="$trial" CFFIXED_USER_HOME="$trial"
export NEONDOJO_NEONGAMMON_MODEL=stage12
printf 'Experimental Stage 12 uses a test library under %s. Cleaning target/ removes it.\n' "$trial"
exec "$app" --main-library "$trial/stage12.sqlite3"
