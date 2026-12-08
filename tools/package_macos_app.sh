#!/usr/bin/env bash
set -euo pipefail

root=$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)

binary="$root/target/local-desktop/release/neondojo-desktop"
app_out="$root/target/local-desktop/NeonDojo.app"
cargo_toml="$root/crates/neondojo-desktop/Cargo.toml"

app_name=NeonDojo
bundle_id=dev.neondojo.desktop
restart_running=false
neongammon_assets="${NEONDOJO_NEONGAMMON_ASSETS:-}"

usage() {
    printf 'Usage: %s [--binary PATH] [--output PATH] [--neongammon-assets DIR] [--standalone-sqlite] [--restart]\n' "$(basename -- "$0")" >&2
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --standalone-sqlite)
            app_name="NeonDojo Standalone"
            bundle_id=dev.neondojo.standalone
            shift
            ;;
        --restart)
            restart_running=true
            shift
            ;;
        --binary)
            [ "$#" -ge 2 ] || { usage; exit 1; }
            binary="$2"
            shift 2
            ;;
        --output)
            [ "$#" -ge 2 ] || { usage; exit 1; }
            app_out="$2"
            shift 2
            ;;
        --neongammon-assets)
            [ "$#" -ge 2 ] || { usage; exit 1; }
            neongammon_assets="$2"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            printf 'Unknown option: %s\n' "$1" >&2
            usage
            exit 1
            ;;
    esac
done

if [ ! -f "$binary" ]; then
    printf 'Error: desktop binary not found at %s\n' "$binary" >&2
    exit 1
fi

if [ ! -f "$cargo_toml" ]; then
    printf 'Error: desktop Cargo.toml not found at %s\n' "$cargo_toml" >&2
    exit 1
fi

# Extract [package] version from crates/neondojo-desktop/Cargo.toml.
version=$(awk '
    /^\[package\][[:space:]]*$/ { in_pkg = 1; next }
    /^\[/ { in_pkg = 0 }
    in_pkg && /^[[:space:]]*version[[:space:]]*=/ {
        sub(/^[^"]*"/, "")
        sub(/".*$/, "")
        print
        exit
    }
' "$cargo_toml")

if [ -z "$version" ]; then
    printf 'Error: could not read [package] version from %s\n' "$cargo_toml" >&2
    exit 1
fi

logo_svg="$root/crates/neondojo-desktop/assets/neondojo-logo.svg"
if [ ! -f "$logo_svg" ]; then
    printf 'Error: neondojo-logo.svg not found at %s\n' "$logo_svg" >&2
    exit 1
fi

# NeonGammon runs on the networks and bearoff database extracted from
# the NeonGammon 5.0.0 wheel. Without --neongammon-assets or
# NEONDOJO_NEONGAMMON_ASSETS, use the extracted assets in this checkout or a
# parent checkout (worktrees live under target/worktrees). The app verifies
# every file against the pinned digests when it loads them.
neongammon_wheel_assets_candidates=(
    "local-data/neongammon-5.0.0/assets"
)
if [ -z "$neongammon_assets" ]; then
    search_dir="$root"
    while :; do
        for rel in "${neongammon_wheel_assets_candidates[@]}"; do
            if [ -d "$search_dir/$rel" ]; then
                neongammon_assets="$search_dir/$rel"
                break 2
            fi
        done
        [ "$search_dir" != "/" ] || break
        search_dir=$(dirname -- "$search_dir")
    done
fi
if [ -n "$neongammon_assets" ]; then
    shopt -s nullglob
    neongammon_models=("$neongammon_assets"/models/*.weights.best)
    shopt -u nullglob
    if [ "${#neongammon_models[@]}" -eq 0 ] || [ ! -f "$neongammon_assets/data/bearoff_1sided.db" ]; then
        printf 'Error: %s holds no NeonGammon models/*.weights.best and data/bearoff_1sided.db\n' "$neongammon_assets" >&2
        exit 1
    fi
else
    printf 'Note: NeonGammon 5.0.0 assets not found; NeonGammon will be unavailable in this bundle.\n' >&2
    printf 'Extract NeonGammon 5.0.0 assets as docs/neongammon-native.md describes, or pass --neongammon-assets DIR.\n' >&2
fi

out_parent=$(dirname -- "$app_out")
mkdir -p "$out_parent"
out_parent_real=$(CDPATH= cd -- "$out_parent" && pwd -P)
app_out_real="$out_parent_real/$(basename -- "$app_out")"
target_exec_real="$app_out_real/Contents/MacOS/neondojo-desktop"
target_exec_raw="$app_out/Contents/MacOS/neondojo-desktop"

running_pids=()
ps_probe_ok=true

find_running_bundle_pids() {
    running_pids=()
    ps_probe_ok=true

    local ps_output
    if ! ps_output=$(ps -axo pid=,args= 2>/dev/null); then
        ps_probe_ok=false
        return 0
    fi

    local line pid cmd seen existing
    while IFS= read -r line; do
        line="${line#"${line%%[![:space:]]*}"}"
        [ -n "$line" ] || continue

        pid="${line%%[[:space:]]*}"
        [[ "$pid" =~ ^[0-9]+$ ]] || continue
        [ "$pid" != "$$" ] || continue

        cmd="${line#"$pid"}"
        cmd="${cmd#"${cmd%%[![:space:]]*}"}"

        if [ "$cmd" = "$target_exec_real" ] \
            || [[ "$cmd" == "$target_exec_real "* ]] \
            || [ "$cmd" = "$target_exec_raw" ] \
            || [[ "$cmd" == "$target_exec_raw "* ]]; then
            seen=false
            for existing in ${running_pids[@]+"${running_pids[@]}"}; do
                if [ "$existing" = "$pid" ]; then
                    seen=true
                    break
                fi
            done
            if [ "$seen" = false ]; then
                running_pids+=("$pid")
            fi
        fi
    done <<< "$ps_output"
}

format_pid_list() {
    local out="" pid
    for pid in "$@"; do
        if [ -n "$out" ]; then
            out="$out, $pid"
        else
            out="$pid"
        fi
    done
    printf '%s' "$out"
}

request_graceful_quit() {
    local pid="$1"
    local result=""
    if command -v osascript >/dev/null 2>&1; then
        result=$(osascript -l JavaScript -e '
            ObjC.import("AppKit");
            function run(argv) {
                var pid = parseInt(argv[0], 10);
                var app = $.NSRunningApplication.runningApplicationWithProcessIdentifier(pid);
                if (app.isNil()) {
                    return "missing";
                }
                return app.terminate() ? "terminated" : "failed";
            }
        ' -- "$pid" 2>/dev/null || true)
    fi
    if [ "$result" != "terminated" ]; then
        kill -TERM "$pid" 2>/dev/null || true
    fi
}

stop_running_bundle_pids() {
    local timeout_tenths="${NEONDOJO_RESTART_TIMEOUT_TENTHS:-50}"
    local pid_list
    pid_list=$(format_pid_list "${running_pids[@]}")
    printf 'Stopping running %s instance(s) before replacing bundle (PID %s)...\n' "$app_name" "$pid_list" >&2

    local pid
    for pid in "${running_pids[@]}"; do
        request_graceful_quit "$pid"
    done

    local attempt=0 remaining=("${running_pids[@]}")
    while :; do
        remaining=()
        for pid in "${running_pids[@]}"; do
            if kill -0 "$pid" 2>/dev/null; then
                remaining+=("$pid")
            fi
        done
        if [ "${#remaining[@]}" -eq 0 ]; then
            return 0
        fi
        if [ "$attempt" -ge "$timeout_tenths" ]; then
            break
        fi
        sleep 0.1
        attempt=$((attempt + 1))
    done

    local remaining_list
    remaining_list=$(format_pid_list "${remaining[@]}")
    printf 'Error: %s did not exit within timeout (PID %s).\n' "$app_name" "$remaining_list" >&2
    printf 'Left %s untouched so the running instance stays intact. Quit it manually and rerun.\n' "$app_out" >&2
    return 1
}

if [ "$restart_running" = true ] && ! command -v open >/dev/null 2>&1; then
    printf 'Error: --restart requires the macOS `open` command\n' >&2
    exit 1
fi

work_dir=$(mktemp -d "$out_parent/package-macos-app.XXXXXX")
cleanup() {
    rm -rf "$work_dir"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

staged_app="$work_dir/NeonDojo.app"
contents_dir="$staged_app/Contents"
macos_dir="$contents_dir/MacOS"
resources_dir="$contents_dir/Resources"

mkdir -p "$macos_dir" "$resources_dir"
cp "$binary" "$macos_dir/neondojo-desktop"
chmod 755 "$macos_dir/neondojo-desktop"
cp "$logo_svg" "$resources_dir/neondojo-logo.svg"
if [ -n "$neongammon_assets" ]; then
    mkdir -p "$resources_dir/neongammon/models" "$resources_dir/neongammon/data"
    cp "${neongammon_models[@]}" "$resources_dir/neongammon/models/"
    cp "$neongammon_assets/data/bearoff_1sided.db" "$resources_dir/neongammon/data/"
fi

# Optional .icns generation when sips and iconutil (plus an SVG rasterizer or
# explicit NEONDOJO_ICON_PNG) are available.
generate_icns() {
    local svg_path="$1"
    local icns_out="$2"

    command -v sips >/dev/null 2>&1 || return 1
    command -v iconutil >/dev/null 2>&1 || return 1

    local base_png=""
    if [ -n "${NEONDOJO_ICON_PNG:-}" ] && [ -f "${NEONDOJO_ICON_PNG}" ]; then
        base_png="${NEONDOJO_ICON_PNG}"
    elif command -v rsvg-convert >/dev/null 2>&1; then
        base_png="$work_dir/icon-1024.png"
        rsvg-convert -w 1024 -h 1024 "$svg_path" -o "$base_png" >/dev/null 2>&1 || return 1
    elif command -v qlmanage >/dev/null 2>&1; then
        local ql_dir="$work_dir/ql"
        mkdir -p "$ql_dir"
        if qlmanage -t -s 1024 -o "$ql_dir" "$svg_path" >/dev/null 2>&1; then
            local ql_png="$ql_dir/$(basename -- "$svg_path").png"
            if [ -s "$ql_png" ]; then
                base_png="$ql_png"
            fi
        fi
    fi

    [ -n "$base_png" ] && [ -s "$base_png" ] || return 1

    local iconset_dir="$work_dir/AppIcon.iconset"
    mkdir -p "$iconset_dir"
    local entry size name
    for entry in \
        "16:icon_16x16.png" \
        "32:icon_16x16@2x.png" \
        "32:icon_32x32.png" \
        "64:icon_32x32@2x.png" \
        "128:icon_128x128.png" \
        "256:icon_128x128@2x.png" \
        "256:icon_256x256.png" \
        "512:icon_256x256@2x.png" \
        "512:icon_512x512.png" \
        "1024:icon_512x512@2x.png"; do
        size="${entry%%:*}"
        name="${entry#*:}"
        sips -z "$size" "$size" -s format png "$base_png" --out "$iconset_dir/$name" >/dev/null 2>&1 || return 1
    done

    iconutil -c icns "$iconset_dir" -o "$icns_out" >/dev/null 2>&1 || return 1
    [ -s "$icns_out" ]
}

icon_plist_entry=""
if generate_icns "$logo_svg" "$resources_dir/AppIcon.icns"; then
    icon_plist_entry=$'    <key>CFBundleIconFile</key>\n    <string>AppIcon</string>'
else
    printf 'Note: skipped AppIcon.icns generation (neondojo-logo.svg bundled in Resources)\n' >&2
fi

deck_documents=""
if [ "$bundle_id" = dev.neondojo.desktop ]; then
    deck_documents='<key>CFBundleDocumentTypes</key><array>
      <dict><key>CFBundleTypeName</key><string>NeonDojo Deck</string>
        <key>CFBundleTypeRole</key><string>Viewer</string><key>LSHandlerRank</key><string>Owner</string>
        <key>LSItemContentTypes</key><array><string>dev.neondojo.deck</string></array></dict>
      <dict><key>CFBundleTypeName</key><string>Anki Package</string>
        <key>CFBundleTypeRole</key><string>Viewer</string><key>LSHandlerRank</key><string>Alternate</string>
        <key>CFBundleTypeExtensions</key><array><string>apkg</string><string>colpkg</string></array></dict>
      </array>
      <key>UTExportedTypeDeclarations</key><array><dict>
        <key>UTTypeIdentifier</key><string>dev.neondojo.deck</string>
        <key>UTTypeDescription</key><string>NeonDojo Deck</string>
        <key>UTTypeConformsTo</key><array><string>public.zip-archive</string></array>
        <key>UTTypeTagSpecification</key><dict><key>public.filename-extension</key><array><string>ndeck</string></array></dict>
      </dict></array>'
fi

cat > "$contents_dir/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
${deck_documents}
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>${app_name}</string>
    <key>CFBundleExecutable</key>
    <string>neondojo-desktop</string>
    <key>CFBundleIdentifier</key>
    <string>${bundle_id}</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>${app_name}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${version}</string>
    <key>CFBundleVersion</key>
    <string>${version}</string>
${icon_plist_entry:+${icon_plist_entry}
}    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSHumanReadableCopyright</key>
    <string>Hendrik Reh (c)2026</string>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
</dict>
</plist>
EOF

if command -v plutil >/dev/null 2>&1; then
    plutil -lint "$contents_dir/Info.plist" >/dev/null
fi

if command -v codesign >/dev/null 2>&1; then
    codesign -s - --force "$macos_dir/neondojo-desktop"
    codesign -s - --force "$staged_app"
    codesign --verify --strict "$staged_app"
elif [ "$(uname -s)" = "Darwin" ]; then
    printf 'Error: codesign not found on macOS\n' >&2
    exit 1
fi

find_running_bundle_pids
if [ "$restart_running" = true ]; then
    if [ "$ps_probe_ok" = false ]; then
        printf 'Error: --restart could not inspect running processes via `ps`\n' >&2
        exit 1
    fi
    if [ "${#running_pids[@]}" -gt 0 ]; then
        stop_running_bundle_pids
    fi
fi

# Replace the previous app bundle only after staging and signing succeeded.
backup_app=""
if [ -e "$app_out" ]; then
    backup_app="$work_dir/NeonDojo.app.prev"
    mv "$app_out" "$backup_app"
fi
if ! mv "$staged_app" "$app_out"; then
    if [ -n "$backup_app" ] && [ -e "$backup_app" ]; then
        mv "$backup_app" "$app_out" || true
    fi
    exit 1
fi

printf 'Packaged %s (version %s)\n' "$app_out" "$version"

if [ "$restart_running" = true ]; then
    printf 'Launching %s\n' "$app_out"
    open "$app_out"
elif [ "${#running_pids[@]}" -gt 0 ]; then
    running_pid_list=$(format_pid_list "${running_pids[@]}")
    printf 'Warning: %s is still running from this bundle path (PID %s).\n' "$app_name" "$running_pid_list" >&2
    printf 'Replacing a running macOS .app bundle invalidates its code signature and breaks\n' >&2
    printf 'macOS Accessibility (including window managers like Raycast) for those processes.\n' >&2
    printf 'Quit the running instance(s) and relaunch %s, or rerun with --restart.\n' "$app_out" >&2
fi
