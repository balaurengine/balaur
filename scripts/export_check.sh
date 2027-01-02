#!/usr/bin/env bash
# Export a game with the template CI just built, and check the result is the
# shape that platform installs or serves. Why it stops there:
# docs/PLAN-mobile-export.md step 1.
#
# Usage: [BALAUR_EXPORTER=<editor>] export_check.sh <ios|ios-sim|android|web>[-2d|-3d|-bare]
set -euo pipefail
cd "$(dirname "$0")/.."

platform=${1:?usage: export_check.sh <ios|ios-sim|android|web>[-2d|-3d|-bare]}
base=${platform%-[23]d}
base=${base%-bare}
# What a variant's examples are written to, beside the platform's own.
suffix=${platform#"$base"}
# The bundletool a release is proven against. One line, so the version and the
# hash below move together.
BUNDLETOOL=1.18.3
dist=$(mkdir -p "${DIST:-dist}" && cd "${DIST:-dist}" && pwd)
work="$dist/export-$platform"
rm -rf "$work"
mkdir -p "$work/runtimes"

step() { printf '\n\033[1m== %s ==\033[0m\n' "$1"; }
fail() { printf '::error::%s\n' "$1"; exit 1; }

step "unpack the template"
archive="$dist/balaur-runtime-$platform.tar.gz"
[ -f "$archive" ] || fail "no $archive — did the template build upload it?"
tar -xzf "$archive" -C "$work/runtimes"
ls "$work/runtimes"

# CI hands it the editor its run built, as a player exports with theirs.
balaur=${BALAUR_EXPORTER:-}
if [ -z "$balaur" ]; then
  step "build the exporter"
  # Headless: exporting compiles scripts and copies files, and never opens a
  # window, so the windowed feature would only cost build time here.
  cargo build --release -p balaur_cli --no-default-features --features headless
  balaur=$PWD/target/release/balaur
fi

step "export a game"
# A one-world template gets an example that uses that world alone, so exporting
# for the platform proves `[export] runtime = "auto"` lands on it; the full one a new
# project from the `viewer` template, which draws: web_smoke.mjs fails a flat canvas.
case $platform in
*-2d) cp -R examples/angrynerds "$work/project" ;;
*-3d) cp -R examples/hello "$work/project" ;;
*-bare) cp -R examples/interface "$work/project" ;;
*) "$balaur" new "$work/project" --template viewer >/dev/null ;;
esac
./scripts/with_icon.sh "$work/project"
# The check states the identity it exports under: the example's own `[apple]`
# and `[android]` tables go first, or the manifest would hold each twice.
drop_table() { # drop_table <table>: [table] and [table.*] out of the manifest
  awk -v table="$1" '
    /^\[/ { skip = ($0 == "[" table "]" || index($0, "[" table ".") == 1) }
    !skip' "$work/project/project.toml" >"$work/project/project.toml.next"
  mv "$work/project/project.toml.next" "$work/project/project.toml"
}
# The capabilities an Apple game declares are export-side, so the check needs a
# project that declares some.
if [ "$base" = ios ] || [ "$base" = ios-sim ]; then
  drop_table apple
  cat >>"$work/project/project.toml" <<'TOML'

[apple]
bundle_id = "org.balaur.example"
version = "1.0.0"
build_number = "1"
team_id = "AB12CD34EF"
min_ios = "15.0"
capabilities = ["sign-in-with-apple", "game-center", "icloud-kv", "in-app-purchase"]

[apple.plist]
ITSAppUsesNonExemptEncryption = false

[apple.collected_data]
user-id = { purposes = ["app-functionality"] }
TOML
fi
# `--bundle apk` and `--bundle aab` on Android: the exporter assembles and signs both, so a
# game built in the editor and one built here take the same path. A string,
# not an array: `"${empty[@]}"` is unbound under `set -u` on bash 3.2.
apk=""
if [ "$base" = android ]; then
  # An export invents no identity, and signs with the debug key only when
  # asked: CI has no release keystore, and what it proves installs anyway.
  drop_table android
  cat >>"$work/project/project.toml" <<'TOML'

[android]
application_id = "org.balaur.example"
version = "1.0.0"
version_code = 1
TOML
  apk="--bundle apk --bundle aab --sign debug"
  # Google ships bundletool apart from the SDK, so the runner has no copy.
  # Pinned by hash: the AAB this proves is the one that jar produces.
  step "bundletool"
  jar="$dist/bundletool.jar"
  want=a099cfa1543f55593bc2ed16a70a7c67fe54b1747bb7301f37fdfd6d91028e29
  [ -f "$jar" ] || curl -sSLo "$jar" \
    https://github.com/google/bundletool/releases/download/$BUNDLETOOL/bundletool-all-$BUNDLETOOL.jar
  got=$(shasum -a 256 "$jar" | cut -d' ' -f1)
  [ "$got" = "$want" ] || fail "bundletool.jar is $got, not the pinned $want"
  export BALAUR_ANDROID_BUNDLETOOL="$jar"
fi
# shellcheck disable=SC2086
(cd "$work" && BALAUR_RUNTIMES="$work/runtimes" \
  "$balaur" export project --target "$base" $apk)

case $base in
ios | ios-sim)
  # The bundle and its executable are named for `[application] name`, as
  # Xcode names both for the product, and so is what the home screen shows.
  title=$(awk -F'"' '/^name *=/ { print $2; exit }' "$work/project/project.toml")
  app="$work/$title.app"
  [ -d "$app" ] || fail "no $app"
  [ -f "$app/game.bpak" ] || fail "the exported .app carries no pack"
  [ -x "$app/$title" ] || fail "the .app's executable is missing or not executable"
  grep -q "<key>CFBundleDisplayName</key><string>$title</string>" "$app/Info.plist" ||
    fail "Info.plist does not name the game as [application] name does ($title)"
  # `file` says arm64 Mach-O for host and iOS alike, so ask the load command.
  # Which one it is depends on the deployment target: LC_BUILD_VERSION names a
  # platform, LC_VERSION_MIN_IPHONEOS names iOS by existing at all.
  if [ "$base" = ios-sim ]; then
    built='platform +IOSSIMULATOR'
  else
    built='platform +IOS( |$)|LC_VERSION_MIN_IPHONEOS'
  fi
  if command -v vtool >/dev/null 2>&1; then
    build=$(vtool -show-build "$app/$title" 2>/dev/null || true)
    grep -qiE "$built" <<<"$build" ||
      fail "the .app executable was not built for $base: $(tr '\n' ' ' <<<"$build")"
  fi
  grep -q '<string>org.balaur.example</string>' "$app/Info.plist" ||
    fail "Info.plist does not carry the project's own bundle identifier"
  grep -q 'ITSAppUsesNonExemptEncryption' "$app/Info.plist" ||
    fail "Info.plist dropped the keys the project declared"
  privacy="$app/PrivacyInfo.xcprivacy"
  [ -f "$privacy" ] || fail "the .app carries no privacy manifest"
  for key in NSPrivacyAccessedAPICategoryFileTimestamp NSPrivacyCollectedDataTypeUserID; do
    grep -q "$key" "$privacy" || fail "the privacy manifest is missing $key"
  done
  # A Mac with Xcode compiles an asset catalog; anywhere else the icon is loose.
  [ -f "$app/Assets.car" ] || [ -f "$app/AppIcon60x60@2x.png" ] ||
    fail "the .app carries no icon"
  grep -q 'CFBundleIcons' "$app/Info.plist" || fail "Info.plist names no icon"
  ent="$work/project.entitlements"
  [ -f "$ent" ] || fail "no entitlements file beside the .app"
  for key in com.apple.developer.applesignin com.apple.developer.game-center \
    com.apple.developer.ubiquity-kvstore-identifier; do
    grep -q "$key" "$ent" || fail "the entitlements are missing $key"
  done
  # Nothing expands $(TeamIdentifierPrefix) outside Xcode, so the identifier
  # has to carry the real team.
  grep -q '<string>AB12CD34EF.org.balaur.example</string>' "$ent" ||
    fail "the iCloud store identifier does not carry the team"
  # A plist codesign cannot parse is one nobody finds until they try to sign.
  if command -v plutil >/dev/null 2>&1; then
    plutil -lint "$app/Info.plist" >/dev/null || fail "Info.plist is not a valid plist"
    plutil -lint "$ent" >/dev/null || fail "the entitlements are not a valid plist"
  fi
  printf '\nexported %s\n' "$app"
  (cd "$work" && tar -czf "$dist/balaur-example-$platform.tar.gz" "$title.app")
  ;;
android)
  layout="$work/project-android"
  [ -d "$layout" ] || fail "no $layout"
  [ -f "$layout/assets/game.bpak" ] || fail "the exported layout carries no pack"
  for abi in arm64-v8a armeabi-v7a x86 x86_64; do
    [ -f "$layout/lib/$abi/libmain.so" ] ||
      fail "the exported layout has no $abi libmain.so"
  done
  grep -q 'package="org.balaur.example"' "$layout/AndroidManifest.xml" ||
    fail "the manifest does not carry the project's own application_id"
  grep -q 'android:icon="@mipmap/icon"' "$layout/AndroidManifest.xml" ||
    fail "the manifest names no icon"
  [ -f "$layout/res/mipmap-anydpi-v26/icon.xml" ] || fail "the layout has no adaptive icon"
  apk="$work/project-android.apk"
  [ -f "$apk" ] || fail "--bundle apk assembled nothing at $apk"
  # The pack has to survive zipping, or the game launches to nothing.
  unzip -l "$apk" | grep -q 'assets/game.bpak' ||
    fail "the assembled APK does not contain assets/game.bpak"
  # An ABI dropped between the layout and the zip is an install a device
  # never gets offered, and nothing else in this run would notice.
  for abi in arm64-v8a armeabi-v7a x86 x86_64; do
    unzip -l "$apk" | grep -q "lib/$abi/libmain.so" ||
      fail "the assembled APK carries no $abi library"
  done
  unzip -l "$apk" | grep -q 'res/mipmap-anydpi-v26/icon.xml' ||
    fail "the assembled APK carries no adaptive icon"
  cp "$apk" "$dist/balaur-example$suffix-debug.apk"

  # The AAB is what Play takes, and the half an APK cannot prove: bundletool
  # has to accept it, and splitting it has to give one APK per ABI.
  aab="$work/project-android.aab"
  [ -f "$aab" ] || fail "--bundle aab bundled nothing at $aab"
  java -jar "$BALAUR_ANDROID_BUNDLETOOL" build-apks --bundle="$aab" \
    --output="$work/split.apks" --overwrite ||
    fail "bundletool would not split the AAB"
  for abi in arm64_v8a armeabi_v7a x86 x86_64; do
    unzip -l "$work/split.apks" | grep -q "splits/base-$abi.apk" ||
      fail "the AAB splits into no $abi APK"
  done
  cp "$aab" "$dist/balaur-example$suffix-debug.aab"
  printf '\nexported %s and %s\n' "$dist/balaur-example$suffix-debug.apk" \
    "$dist/balaur-example$suffix-debug.aab"
  ;;
web)
  out="$work/project-web"
  [ -d "$out" ] || fail "no $out"
  # The four files a static host has to serve, and the page that names them.
  for f in index.html balaur.js balaur_bg.wasm game.bpak; do
    [ -s "$out/$f" ] || fail "the web export has no $f"
  done
  grep -q 'game.bpak' "$out/index.html" ||
    fail "the page does not fetch the pack beside it"
  grep -q 'balaur.js' "$out/index.html" ||
    fail "the page does not load the wasm glue beside it"
  for f in icon.png icon-dark.png manifest.webmanifest; do
    [ -s "$out/$f" ] || fail "the web export has no $f"
  done
  grep -q 'rel="icon"' "$out/index.html" || fail "the page links no favicon"
  # Booted, not only listed: the template has no compiler, so this is what
  # proves the pack's compiled scripts read back on a 32-bit runtime.
  node scripts/web_smoke.mjs "$out"
  printf '\nexported %s\n' "$out"
  (cd "$work" && tar -czf "$dist/balaur-example-$platform.tar.gz" "project-web")
  ;;
*) fail "unknown platform \"$platform\" (expected ios, ios-sim, android or web, each with -2d, -3d or -bare)" ;;
esac

rm -rf "$work"
step "done"
