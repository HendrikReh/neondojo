#!/usr/bin/env bash
# Refuse to release an app bundle that lacks a license or an engine's files or carries
# BGBlitz's.
#
#   tools/check_release_bundle.sh path/to/NeonDojo.app
#
# Away from the Mac that built it, the app finds NeonGammon's and PureTD's
# files only in its own bundle, so a bundle without them ships without the
# engine. tools/package_macos_app.sh copies them and only notes what it could
# not find. TachiAI reads BGBlitz's weights from the user's BGBlitz
# installation; they are never distributed with NeonDojo.
set -euo pipefail

if [ "$#" -ne 1 ]; then
    printf 'Usage: %s path/to/NeonDojo.app\n' "$(basename -- "$0")" >&2
    exit 2
fi
app="$1"
resources="$app/Contents/Resources"
failed=0

require() {
    if [ ! -s "$resources/$1" ]; then
        printf 'Error: the bundle lacks Contents/Resources/%s\n' "$1" >&2
        failed=1
    fi
}

shopt -s nullglob
neongammon_models=("$resources"/neongammon/models/*.weights.best)
shopt -u nullglob
if [ "${#neongammon_models[@]}" -ne 21 ]; then
    printf 'Error: expected 21 stage11r networks in Contents/Resources/neongammon/models, found %s\n' "${#neongammon_models[@]}" >&2
    failed=1
fi
require "LICENSE"
require "MPL-2.0.txt"
require "neongammon/data/bearoff_1sided.db"
require "puretd/cubeful_money_768_768_512_256_256.bin"
require "puretd/cubeless_prob5_768_768_512_256_256.bin"
require "puretd/bg_bearoff_c.bin"
require "puretd/LICENSE"

if [ -d "$app" ]; then
    foreign=$(find "$app" \( -iname '*blitz*' -o -iname '*tachi*' -o -iname '*bebop*' \) -print)
    if [ -n "$foreign" ]; then
        printf 'Error: the bundle holds files that look like BGBlitz data, which must not ship:\n%s\n' "$foreign" >&2
        failed=1
    fi
fi

if [ "$failed" -ne 0 ]; then
    printf 'Rebuild the bundle with the NeonGammon and PureTD assets in place (tools/package_macos_app.sh --help).\n' >&2
    exit 1
fi
printf 'Engine files in %s: NeonGammon and PureTD complete, no BGBlitz data.\n' "$app"
