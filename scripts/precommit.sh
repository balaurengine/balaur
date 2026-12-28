#!/usr/bin/env bash
# Everything CI checks that this machine can, before a commit goes out.
#
# Feature shapes thrash a target directory, not runs: each odd shape keeps its
# own, and the default shape stays in `target/` so a plain `cargo test` is
# never cold.
#
# Usage: precommit.sh [--files|--lints|--full|--e2e] [--fix] [--bump[=minor|major|0.4.2]]
set -uo pipefail
cd "$(dirname "$0")/.."
. scripts/features.sh

# Monitor mode puts each stream in its own process group, so an interrupt
# reaches the cargo tree under it rather than orphaning a build holding locks.
set -m

# The lints read TOML with tomllib, Python 3.11's, and a Mac's own python3
# is older: every `python3` below runs the first that has it.
for candidate in python3.13 python3.12 python3.11; do
  if ! python3 -c 'import tomllib' 2> /dev/null && command -v "$candidate" > /dev/null; then
    eval "python3() { $candidate \"\$@\"; }"
  fi
done

mode=--full
fix=0
bump=""
for arg in "$@"; do
  case $arg in
    --files|--lints|--full|--e2e) mode=$arg ;;
    --fix) fix=1 ;;
    --bump) bump=patch ;;
    --bump=?*) bump=${arg#--bump=} ;;
    *) printf 'usage: precommit.sh [--files|--lints|--full|--e2e] [--fix] [--bump[=<to>]]\n' >&2; exit 2 ;;
  esac
done

if [ "$mode" = --full ] || [ "$mode" = --e2e ]; then
  command -v cargo-nextest >/dev/null 2>&1 || {
    printf 'the tests need cargo-nextest (cargo install cargo-nextest --locked)\n' >&2
    exit 2
  }
fi

logs=target/precommit
mkdir -p "$logs"

# The terminal, kept open past the redirection each stream's output goes
# through: the logs are for reading afterwards, this is for watching.
exec 3>&1
say() { printf '%s\n' "$*" >&3; }

# One stage of one stream, announced as it starts and again as it lands.
# Several streams run at once, so every line carries the stream's name.
step() { # step <label> <command...>
  local label=$1
  shift
  printf '%-9s %-38s ...\n' "$stream" "$label" >&3
  local at
  at=$(date +%s)
  "$@"
  local rc=$?
  local mark='\033[32mok\033[0m'
  [ $rc -eq 0 ] || mark='\033[1;31mFAILED\033[0m'
  printf '%-9s %-38s %b %3ds\n' "$stream" "$label" "$mark" $(( $(date +%s) - at )) >&3
  return $rc
}

# The stream that compiles the workspace gets half the machine and the short
# ones share the rest: an even split left the long pole on a third of the
# cores long after the others had finished.
cores=$(sysctl -n hw.ncpu 2>/dev/null || nproc 2>/dev/null || echo 4)
host_jobs=$(( cores > 2 ? cores / 2 : 1 ))
side_jobs=$(( cores > 4 ? cores / 4 : 1 ))

names=() pids=()
start() { # start <name> <command...>
  local name=$1
  shift
  rm -f "$logs/$name.secs"
  ( stream=$name
    local s=$(date +%s)
    "$@" >"$logs/$name.log" 2>&1
    local rc=$?
    printf '%s' $(( $(date +%s) - s )) >"$logs/$name.secs"
    exit $rc ) &
  names+=("$name")
  pids+=($!)
}

stop_all() {
  local pid
  for pid in "${pids[@]}"; do kill -- "-$pid" 2>/dev/null; done
}
trap 'printf "\ninterrupted\n"; stop_all; exit 130' INT TERM

# A shape's own directory, so a feature switch never touches `target/`.
shape() { # shape <dir> <cargo args...>
  local dir=$1
  shift
  env CARGO_TARGET_DIR="target/shape/$dir" cargo "$@"
}

# Incremental off: nothing iterates in a shape. Test threads capped because
# libtest otherwise takes one per core, in every binary, on top of the host
# stream's own.
side_env() {
  export CARGO_BUILD_JOBS=$side_jobs CARGO_INCREMENTAL=0 RUST_TEST_THREADS=$side_jobs
}

# The checks that only read files: seconds, no compiler, and the ones that
# fail most often. Their own tier, so a commit can be checked in one breath.
files_stream() {
  local bad=0
  step 'cargo fmt' cargo fmt --all --check || bad=1
  step 'house lints' python3 scripts/house_lints.py --fail-on-error || bad=1
  step 'house lint fixtures' python3 scripts/house_lints_fixtures.py || bad=1
  step 'copy lints' python3 scripts/copy_lints.py --fail-on-error || bad=1
  step 'comment lints' python3 scripts/comment_lints.py --fail-on-error || bad=1
  step 'string lints' python3 scripts/string_lints.py --fail-on-error || bad=1
  step 'prose lints' python3 scripts/prose_lints.py --fail-on-error || bad=1
  step 'api lints' python3 scripts/api_lints.py --api-json docs/generated/api.json --fail-on-error || bad=1
  step 'third-party notices' python3 scripts/third_party_notices.py --check || bad=1
  step 'steam bindings' python3 scripts/gen_steam.py --check || bad=1
  step 'play libraries' python3 -I scripts/play_libraries.py --check || bad=1
  return $bad
}

# The default shape, in `target/`: the file lints first because they cost
# seconds and fail most often, then everything that compiles it. Nothing here
# stops at the first failure, so one run names them all.
host_stream() {
  export CARGO_BUILD_JOBS=$host_jobs
  local bad=0
  files_stream || bad=1
  step 'clippy workspace' cargo clippy --workspace --all-targets -- -D warnings || bad=1
  if [ "$mode" != "--lints" ]; then
    # A process per test: libtest runs a binary's tests as threads of one
    # process, where one test's log lines land in another's assertions.
    step 'tests' cargo suite --no-fail-fast || bad=1
    step 'scripts checked' ./scripts/check_scripts.sh || bad=1
    # docs.yml denies rustdoc's warnings, which is how a dead intra-doc link
    # is caught; without the flag this passed locally and failed on push.
    step 'rustdoc' env RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps --lib || bad=1
    step 'generated docs' python3 scripts/gen_docs.py --check || bad=1
  fi
  return $bad
}

# The feature flags no default build compiles. `apple`'s frameworks need a
# Mac; the greeter is out of the workspace, so nothing else reaches it.
features_stream() {
  side_env
  local bad=0
  step 'clippy extensions' shape ext clippy -p balaur_plugin -p balaur --features balaur/extensions --all-targets -- -D warnings || bad=1
  if [ "$(uname)" = "Darwin" ]; then
    step 'clippy apple' shape apple clippy -p balaur_apple -p balaur --features balaur/apple --all-targets -- -D warnings || bad=1
  fi
  # The game templates package.sh builds: one physics world each, neither,
  # and the server with no window. Only their own build compiles that feature mix.
  local world
  for world in 2d 3d bare; do
    step "clippy template $world" shape variant clippy -p balaur_cli --no-default-features \
      --features "window,extensions,parallel,$(game_features $world)" -- -D warnings || bad=1
  done
  step 'clippy template server' shape variant clippy -p balaur_cli --no-default-features \
    --features "$SERVER_FEATURES,extensions" -- -D warnings || bad=1
  step 'clippy greeter' cargo clippy --manifest-path examples/extension_greeter/Cargo.toml \
    --target-dir target/shape/greeter --all-targets -- -D warnings || bad=1
  # Out of the workspace as well, and otherwise built only at night.
  step 'check fuzz' env RUSTFLAGS='--cfg fuzzing' cargo check --manifest-path fuzz/Cargo.toml \
    --target-dir target/shape/fuzz || bad=1
  # lint.yml's fourth job, which warns and never fails. Skipped when the tool
  # is absent, because it is the one check here that needs the network.
  if command -v cargo-deny >/dev/null 2>&1; then
    step 'cargo deny' cargo deny check advisories bans sources ||
      printf 'cargo deny: findings above are warnings, not failures\n'
  else
    printf 'cargo-deny not installed, skipped (cargo install cargo-deny --locked)\n'
  fi
  return $bad
}

# The shapes test.yml runs the engine in and `--workspace` never builds, each in
# its own directory: the dlopen path, and the subsystems switched off.
shapes_stream() {
  side_env
  local bad=0
  step 'extension tests' shape exttest nextest run -p balaur_plugin -p balaur \
    --features balaur/extensions --no-fail-fast -E 'test(/^(extensions?|c_extension)::/)' || bad=1
  step 'no-default build' shape nodefault build -p balaur_cli --no-default-features || bad=1
  step 'no-default core tests' shape nodefault nextest run -p balaur_core --no-default-features || bad=1
  step 'no-default physics tests' shape nodefault nextest run -p balaur_physics \
    --no-default-features --features physics2d,physics3d || bad=1
  return $bad
}

# The live Gamend suites, the example pipeline and the editor as native code:
# minutes, so they are their own tier rather than part of every commit.
e2e_stream() {
  export CARGO_BUILD_JOBS=$side_jobs RUST_TEST_THREADS=$side_jobs
  local bad=0
  step 'e2e tests' ./scripts/e2e_tests.sh || bad=1
  step 'e2e examples' ./scripts/e2e.sh || bad=1
  # Its own shape; the C of every editor script takes minutes, both Mac slices.
  step 'editor as native code' env CARGO_TARGET_DIR=target/shape/headless \
    ./scripts/editor_native.sh target/shape/headless/editor-native || bad=1
  return $bad
}

# The web editor module's features (scripts/package_play.sh), which reach every
# browser file; then the defaults.
wasm_stream() {
  side_env
  local bad=0
  step 'clippy wasm' shape wasm clippy --target wasm32-unknown-unknown -p balaur_cli \
    --no-default-features --features audio,flac,mp3,mp4,vorbis,wav,opus,microphone,http,websocket,webtransport,multiplayer,browser,apple,google,window,webgl,physics2d,physics3d,import,editor,bs-wasmi,bs-web \
    -- -D warnings || bad=1
  step 'clippy wasm default' shape wasm-default clippy --target wasm32-unknown-unknown \
    -p balaur_cli -- -D warnings || bad=1
  return $bad
}

# The NDK's clang for aarch64-linux-android26, which has to build the C and C++
# a few dependencies carry even to type-check them. Empty when there is no NDK.
ndk_bin() {
  local root=${ANDROID_NDK_ROOT:-${ANDROID_NDK_HOME:-}} host=linux-x86_64
  [ "$(uname)" = "Darwin" ] && host=darwin-x86_64
  if [ -z "$root" ]; then
    for root in "${ANDROID_HOME:-$HOME/Library/Android/sdk}"/ndk/*; do
      [ -d "$root/toolchains" ] && break
    done
  fi
  local bin="$root/toolchains/llvm/prebuilt/$host/bin"
  [ -x "$bin/aarch64-linux-android26-clang" ] && printf '%s' "$bin"
}

has_target() { rustup target list --installed | grep -qx "$1"; }

# The Android and iOS code no host sweep compiles, then the iOS template's own
# features. Skipped rather than failed without the target or the NDK.
mobile_stream() {
  side_env
  local bad=0 bin
  bin=$(ndk_bin)
  if [ -n "$bin" ] && has_target aarch64-linux-android; then
    export CC_aarch64_linux_android="$bin/aarch64-linux-android26-clang"
    export CXX_aarch64_linux_android="$bin/aarch64-linux-android26-clang++"
    export AR_aarch64_linux_android="$bin/llvm-ar"
    # Clippy calls every thread_local! on Android one that could be `const`,
    # one that is too: std keeps no native thread locals there (1.98).
    step 'clippy android' shape android clippy --workspace --all-targets \
      --target aarch64-linux-android -- -D warnings \
      -A clippy::missing_const_for_thread_local || bad=1
  else
    printf 'no Android NDK or aarch64-linux-android target, clippy android skipped\n'
  fi
  if [ "$(uname)" = "Darwin" ] && has_target aarch64-apple-ios; then
    export IPHONEOS_DEPLOYMENT_TARGET=15.0
    step 'clippy ios' shape ios clippy --workspace --all-targets \
      --target aarch64-apple-ios -- -D warnings || bad=1
    step 'clippy ios template' shape ios clippy -p balaur_cli --features apple \
      --target aarch64-apple-ios -- -D warnings || bad=1
  elif [ "$(uname)" = "Darwin" ]; then
    printf 'no aarch64-apple-ios target, clippy ios skipped\n'
  fi
  return $bad
}

# Opt in, and before any stream starts: every stream reads what this rewrites,
# and it rewrites the whole checkout, other work in progress included.
if [ $fix -eq 1 ]; then
  say "cargo fmt --all"
  cargo fmt --all || exit 1
fi

# Before the streams as well: they check the files this writes.
if [ -n "$bump" ]; then
  case $bump in
    patch|minor|major) ./scripts/bump_version.sh "$bump" || exit 1 ;;
    *) ./scripts/bump_version.sh --set "$bump" || exit 1 ;;
  esac
  python3 scripts/third_party_notices.py || exit 1
  say "docs/generated, which builds the engine first"
  python3 scripts/gen_docs.py || exit 1
fi

if [ "$mode" = "--files" ]; then
  start files files_stream
  # A description in the source is a line of docs/generated: a change under
  # crates/ checks them too, about a minute on a built target.
  if git status --porcelain -- crates | grep -q .; then
    start docs step 'generated docs' python3 scripts/gen_docs.py --check
  fi
  # A script's node and unwrap checks read the whole project it is in.
  if git status --porcelain -- editor examples crates | grep -q .; then
    start scripts step 'scripts checked' ./scripts/check_scripts.sh
  fi
else
  start host host_stream
  start features features_stream
  start wasm wasm_stream
  start mobile mobile_stream
  if [ "$mode" != "--lints" ]; then
    start shapes shapes_stream
  fi
  if [ "$mode" = "--e2e" ]; then
    start e2e e2e_stream
  fi
fi

say ""
say "$(printf '\033[1m%s\033[0m in parallel, output under %s' "${names[*]}" "$logs")"
say ""

failed=()
for i in "${!pids[@]}"; do
  wait "${pids[$i]}" || failed+=("${names[$i]}")
done

# `${a[@]+...}`: an empty array under `set -u` is unbound to bash 3.2, the
# Mac's own, so a run where every stream passed would end on that error.
for name in ${failed[@]+"${failed[@]}"}; do
  printf '\n\033[1;31m== %s ==\033[0m\n' "$name"
  tail -30 "$logs/$name.log"
done

printf '\n'
for name in "${names[@]}"; do
  secs=$(cat "$logs/$name.secs" 2>/dev/null || echo 0)
  printf '%-10s %3dm%02ds\n' "$name" $(( secs / 60 )) $(( secs % 60 ))
done

if [ ${#failed[@]} -gt 0 ]; then
  printf '\n\033[1;31m%d failed: %s\033[0m (logs under %s)\n' \
    "${#failed[@]}" "${failed[*]}" "$logs"
  exit 1
fi
printf '\n\033[1;32mready to commit\033[0m\n'
