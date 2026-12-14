#!/usr/bin/env bash
# Compiles Tile's macOS 26 (Tahoe) layered Liquid Glass icon bundle
# (apps/tile/icons/Tile.icon) into Assets.car via `xcrun actool` in a plain
# shell (avoiding tauri-apps/tauri#16386's ibtoold spawn issue), verifies the
# compiled catalog and CFBundleIconName, and emits a Tauri v2 config overlay
# that injects Resources/Assets.car and CFBundleIconName=Tile while preserving
# Tauri's icon.icns fallback (CFBundleIconFile) for macOS 10.15-15.
#
# Also provides `--verify-app <path/to/Tile.app>` to assert the bundled .app
# contains both Assets.car and icon.icns with matching Info.plist keys.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

ICON_SOURCE="$REPO_ROOT/apps/tile/icons/Tile.icon"
OUT_DIR="$REPO_ROOT/target/macos-icon"
OVERLAY_PATH="$REPO_ROOT/apps/tile/tauri.macos-icon.conf.json"
ICON_NAME="Tile"
PREVIEW_DIR=""
VERIFY_APP=""
WRITE_OVERLAY=1

usage() {
  cat <<'EOF'
Usage:
  scripts/compile-macos-icon.sh [options]
  scripts/compile-macos-icon.sh --verify-app <path/to/Tile.app> [--icon-name Tile]

Options:
  --source <path>           Path to the .icon bundle (default: apps/tile/icons/Tile.icon)
  --out-dir <path>          Directory for Assets.car and plist outputs (default: target/macos-icon)
  --overlay <path>          Path to write Tauri config overlay JSON (default: apps/tile/tauri.macos-icon.conf.json)
  --no-overlay              Skip writing the Tauri config overlay JSON
  --icon-name <name>        Expected CFBundleIconName (default: Tile)
  --render-previews <dir>   If Apple's ictool is installed, render 512x512 previews to <dir>
  --verify-app <path>       Verify a built Tile.app contains Assets.car, icon.icns, and Info.plist icon keys
  -h, --help                Show this help
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --source)
      ICON_SOURCE="$2"
      shift 2
      ;;
    --out-dir)
      OUT_DIR="$2"
      shift 2
      ;;
    --overlay)
      OVERLAY_PATH="$2"
      shift 2
      ;;
    --no-overlay)
      WRITE_OVERLAY=0
      shift
      ;;
    --icon-name)
      ICON_NAME="$2"
      shift 2
      ;;
    --render-previews)
      PREVIEW_DIR="$2"
      shift 2
      ;;
    --verify-app)
      VERIFY_APP="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

require_macos() {
  if [ "$(uname -s)" != "Darwin" ]; then
    echo "error: scripts/compile-macos-icon.sh requires macOS" >&2
    exit 1
  fi
}

verify_assets_car() {
  local car_path="$1"
  local expected_name="$2"

  if [ ! -s "$car_path" ]; then
    echo "error: Assets.car missing or empty at $car_path" >&2
    exit 1
  fi

  local info_json
  info_json="$(xcrun --sdk macosx assetutil --info "$car_path")"

  if ! printf '%s\n' "$info_json" | jq -e --arg name "$expected_name" 'any(.[]; .Name == $name)' >/dev/null; then
    echo "error: Assets.car at $car_path does not contain any rendition named '$expected_name'" >&2
    printf '%s\n' "$info_json" | jq '[.[] | {Name, AssetType, Appearance, Idiom}]' >&2 || true
    exit 1
  fi

  local count
  count="$(printf '%s\n' "$info_json" | jq --arg name "$expected_name" '[.[] | select(.Name == $name)] | length')"
  local appearances
  appearances="$(printf '%s\n' "$info_json" | jq -r --arg name "$expected_name" '[.[] | select(.Name == $name) | (.Appearance // "Default")] | unique | join(", ")')"
  echo "Verified Assets.car ($car_path): $count '$expected_name' rendition(s); appearances: $appearances"
}

verify_app_bundle() {
  local app_path="$1"
  local plist_path="$app_path/Contents/Info.plist"
  local car_path="$app_path/Contents/Resources/Assets.car"
  local icns_path="$app_path/Contents/Resources/icon.icns"

  if [ ! -d "$app_path" ]; then
    echo "error: app bundle not found: $app_path" >&2
    exit 1
  fi
  if [ ! -f "$plist_path" ]; then
    echo "error: Info.plist not found: $plist_path" >&2
    exit 1
  fi

  plutil -lint "$plist_path" >/dev/null

  local actual_icon_name
  actual_icon_name="$(/usr/libexec/PlistBuddy -c "Print :CFBundleIconName" "$plist_path" 2>/dev/null || true)"
  if [ "$actual_icon_name" != "$ICON_NAME" ]; then
    echo "error: expected CFBundleIconName='$ICON_NAME' in $plist_path, got '${actual_icon_name:-<unset>}'" >&2
    exit 1
  fi

  local actual_icon_file
  actual_icon_file="$(/usr/libexec/PlistBuddy -c "Print :CFBundleIconFile" "$plist_path" 2>/dev/null || true)"
  if [ "$actual_icon_file" != "icon.icns" ]; then
    echo "error: expected CFBundleIconFile='icon.icns' in $plist_path (macOS 10.15-15 fallback), got '${actual_icon_file:-<unset>}'" >&2
    exit 1
  fi

  if [ ! -s "$icns_path" ]; then
    echo "error: fallback icon.icns missing or empty at $icns_path" >&2
    exit 1
  fi

  verify_assets_car "$car_path" "$ICON_NAME"
  echo "Verified macOS icon bundle ($app_path): CFBundleIconName=$actual_icon_name, CFBundleIconFile=$actual_icon_file, icon.icns + Assets.car present"
}

find_ictool() {
  local dev_dir=""
  dev_dir="$(xcode-select -p 2>/dev/null || true)"
  local candidates=(
    "${dev_dir}/../Applications/Icon Composer.app/Contents/Executables/ictool"
    "/Applications/Xcode.app/Contents/Applications/Icon Composer.app/Contents/Executables/ictool"
    "/Applications/Icon Composer.app/Contents/Executables/ictool"
  )
  local candidate
  for candidate in "${candidates[@]}"; do
    if [ -x "$candidate" ]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  return 1
}

require_macos

if [ -n "$VERIFY_APP" ]; then
  verify_app_bundle "$VERIFY_APP"
  exit 0
fi

if [ ! -d "$ICON_SOURCE" ] || [ ! -f "$ICON_SOURCE/icon.json" ]; then
  echo "error: .icon bundle not found or missing icon.json: $ICON_SOURCE" >&2
  exit 1
fi

if ! xcrun --find actool >/dev/null 2>&1; then
  echo "error: xcrun actool not found; install Xcode 26 or newer" >&2
  exit 1
fi

actool_version="$(xcrun actool --version --output-format=human-readable-text | awk -F': ' '/short-bundle-version/ {print $2; exit}' | tr -d '[:space:]')"
actool_major="${actool_version%%.*}"
if [ -z "$actool_major" ] || ! [ "$actool_major" -eq "$actool_major" ] 2>/dev/null || [ "$actool_major" -lt 26 ]; then
  echo "error: Xcode 26+ actool is required to compile .icon bundles (found short-bundle-version='${actool_version:-unknown}')" >&2
  exit 1
fi
echo "Using actool $actool_version"

rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR"
ABS_OUT_DIR="$(cd "$OUT_DIR" && pwd)"

PARTIAL_PLIST="$ABS_OUT_DIR/partial.plist"
ACTOOL_LOG="$ABS_OUT_DIR/actool.log"
ASSETS_CAR="$ABS_OUT_DIR/Assets.car"
INFO_PLIST_FRAGMENT="$ABS_OUT_DIR/Info.macos-icon.plist"

xcrun actool "$ICON_SOURCE" \
  --compile "$ABS_OUT_DIR" \
  --output-format human-readable-text \
  --notices \
  --warnings \
  --errors \
  --output-partial-info-plist "$PARTIAL_PLIST" \
  --app-icon "$ICON_NAME" \
  --include-all-app-icons \
  --enable-on-demand-resources NO \
  --development-region en \
  --target-device mac \
  --minimum-deployment-target 26.0 \
  --platform macosx \
  2>&1 | tee "$ACTOOL_LOG"

if grep -Eq '(com\.apple\.actool\.(document\.)?(warnings|errors)|^.*: (warning|error):)' "$ACTOOL_LOG"; then
  echo "error: actool reported warnings or errors (see $ACTOOL_LOG)" >&2
  exit 1
fi

if [ ! -f "$PARTIAL_PLIST" ]; then
  echo "error: actool did not emit partial Info.plist at $PARTIAL_PLIST" >&2
  exit 1
fi

emitted_icon_name="$(/usr/libexec/PlistBuddy -c "Print :CFBundleIconName" "$PARTIAL_PLIST" 2>/dev/null || true)"
if [ "$emitted_icon_name" != "$ICON_NAME" ]; then
  echo "error: actool partial plist reported CFBundleIconName='${emitted_icon_name:-<unset>}', expected '$ICON_NAME'" >&2
  exit 1
fi

verify_assets_car "$ASSETS_CAR" "$ICON_NAME"

# Emit a minimal Info.plist fragment setting ONLY CFBundleIconName. Merging
# actool's partial.plist directly would also overwrite CFBundleIconFile and
# break Tauri's icon.icns fallback on macOS 10.15-15.
cat > "$INFO_PLIST_FRAGMENT" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIconName</key>
  <string>${ICON_NAME}</string>
</dict>
</plist>
EOF
plutil -lint "$INFO_PLIST_FRAGMENT" >/dev/null

if [ "$WRITE_OVERLAY" -eq 1 ]; then
  mkdir -p "$(dirname "$OVERLAY_PATH")"
  jq -n \
    --arg assets_car "$ASSETS_CAR" \
    --arg info_plist "$INFO_PLIST_FRAGMENT" \
    '{
      bundle: {
        macOS: {
          files: {
            "Resources/Assets.car": $assets_car
          },
          infoPlist: $info_plist
        }
      }
    }' > "$OVERLAY_PATH"
  echo "Wrote Tauri macOS icon config overlay: $OVERLAY_PATH"
fi

if [ -n "$PREVIEW_DIR" ]; then
  if ictool_bin="$(find_ictool)"; then
    mkdir -p "$PREVIEW_DIR"
    echo "Rendering previews with $ictool_bin into $PREVIEW_DIR"
    for rendition in Default Dark ClearLight ClearDark TintedLight TintedDark; do
      "$ictool_bin" "$ICON_SOURCE" \
        --export-image \
        --output-file "$PREVIEW_DIR/${ICON_NAME}-${rendition}.png" \
        --platform macOS \
        --rendition "$rendition" \
        --width 512 \
        --height 512 \
        --scale 1
    done
    ls -lh "$PREVIEW_DIR"
  else
    echo "Note: Apple ictool not found on this runner; skipping preview rendering."
  fi
fi
