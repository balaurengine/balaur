#!/usr/bin/env bash
# Seeded random input fed to the editor or to a game: widget clicks, pointer
# moves, clicks, drags, scrolls and keys. It fails on a crash, a hang or a
# logged ERROR or WARN, nothing else. Every run is `--monkey`, so a link, a
# file dialog, an export or a second editor it reaches answers as cancelled.
#   scripts/monkey.sh [example...]        the editor, on each example
#   scripts/monkey.sh --game <project>    the game itself, on a copy of it
#   BALAUR_MONKEY_SEEDS="1 2"  BALAUR_MONKEY_FRAMES=2500  BALAUR_MONKEY_SECONDS=600
# A game's run is recorded at a fixed tick to target/monkey/<tag>.replay, and
# its copy kept beside it when the run failed, or always under
# BALAUR_MONKEY_KEEP=1: `balaur replay` plays it back. BALAUR_MONKEY_CLIP=1
# takes every fourth frame, the editor's input overlay on, into
# target/monkey/<tag>.mp4 (ffmpeg), or a folder of PNGs without ffmpeg.
# A dead end (nothing to press, or a screen every press leaves unchanged)
# fails the run. A widget out of view is scrolled to as a reader would; one
# no scrolling brings into view is `out of reach`. A press nothing answered,
# a slow one with no feedback, and one out of reach go
# to target/monkey/<tag>.alerts, a press that reached a held-back call marked
# so; BALAUR_MONKEY_STRICT=1 fails on the rest.
# It remembers what it saw and pressed in target/monkey/memory/<name>.json
# from run to run, and each run says its coverage: the share of the widgets
# seen that were pressed. BALAUR_MONKEY_UNTIL_DONE=1 runs seed after seed
# until that is 100%, or three runs press nothing new (at most
# BALAUR_MONKEY_MAX_RUNS, 20); BALAUR_MONKEY_FRESH=1 forgets first.
set -uo pipefail
cd "$(dirname "$0")/.."

game=
if [ "${1:-}" = --game ]; then
  [ -n "${2:-}" ] && [ -f "$2/project.toml" ] || { echo "--game needs a project folder" >&2; exit 2; }
  game=$(cd "$2" && pwd)
  shift 2
fi
examples=("$@")
[ ${#examples[@]} -gt 0 ] || examples=(hello angrynerds interface rig tiles objects)
[ -n "$game" ] && examples=("$(basename "$game")")
seeds=${BALAUR_MONKEY_SEEDS:-1 2}
frames=${BALAUR_MONKEY_FRAMES:-2500}
seconds=${BALAUR_MONKEY_SECONDS:-600}
clip=${BALAUR_MONKEY_CLIP:-}
keep=${BALAUR_MONKEY_KEEP:-}
strict=${BALAUR_MONKEY_STRICT:-}
stand_ins=${BALAUR_STAND_INS:-}
until_done=${BALAUR_MONKEY_UNTIL_DONE:-}
max_runs=${BALAUR_MONKEY_MAX_RUNS:-20}
fresh=${BALAUR_MONKEY_FRESH:-}
# The held-back calls log at debug; the alerts read them to excuse a press.
export RUST_LOG="${RUST_LOG:-info,balaur_core::replay=debug}"
out=$PWD/target/monkey
mkdir -p "$out/bin" "$out/memory"

if [ -n "${BALAUR_BIN:-}" ]; then
  built=${BALAUR_BIN%.exe}
else
  cargo editor -q || exit 1
  built=${CARGO_TARGET_DIR:-target}/debug/balaur
fi
exe=
[ -f "$built.exe" ] && exe=.exe
bin="$out/bin/balaur$exe"
# A new file, renamed over the old: a run still going may hold the old one.
cp "$built$exe" "$bin.$$" && mv -f "$bin.$$" "$bin"


# A game's copy, never the game: the monkey's script and its scene go into
# it, and whatever the game saves stays there.
game_copy() { # game_copy <dest> <seed> <capture> <memory>
  rsync -a --exclude /_build --exclude /.git --exclude /target "$game/" "$1/"
  mkdir -p "$1/monkey"
  monkey_script "$2" "$3" "$4" >"$1/monkey/monkey.bs"
  main=$(sed -n 's/^main_scene *= *"\(.*\)"/\1/p' "$1/project.toml" | head -1)
  # The instance keeps the name of the main scene's root: a game finds its
  # own nodes by path from there ("App/Shell/Main/Content").
  root=$(sed -n 's/^name *= *"\(.*\)"/\1/p' "$1/$main" | head -1)
  printf '[[nodes]]\nid = "game"\nname = "%s"\ninstance = "%s"\n\n[[nodes]]\nid = "monkey"\nname = "Monkey"\nparent = "game"\nscript = { source = "monkey/monkey.bs" }\n' \
    "${root:-Game}" "$main" >"$1/monkey/scene.toml"
}

# The script with its seed, where it captures frames ("" for none) and the
# file it remembers in.
monkey_script() { # monkey_script <seed> <capture> <memory>
  sed -e "s/^const SEED: int = 1;/const SEED: int = $1;/" \
    -e "s|^const CAPTURE: str = \"\";|const CAPTURE: str = \"$2\";|" \
    -e "s|^const MEMORY: str = \"\";|const MEMORY: str = \"$3\";|" scripts/plugins/monkey.bs
}

failed=()
for example in "${examples[@]}"; do
  kept=$out/memory/$example.json
  [ -n "$fresh" ] && rm -f "$kept"
  read -ra seed_list <<<"$seeds"
  runs=0 idle=0 best=-1
  while :; do
    if [ -n "$until_done" ]; then
      seed=$((runs + 1))
    else
      [ "$runs" -ge ${#seed_list[@]} ] && break
      seed=${seed_list[$runs]}
    fi
    runs=$((runs + 1))
    tag=$example-$seed
    copy=$out/copies/$tag
    rm -rf "$copy"
    mkdir -p "$out/copies"
    printf '%-24s ' "$tag"
    capture=
    overlay=()
    rm -rf "$out/$tag-frames" "$out/$tag.mp4" "$out/$tag.replay"
    # No recent project, preference or sign-in of the developer's in the
    # monkey's reach, and none of another run's.
    export BALAUR_DATA_DIR="$out/data/$tag"
    rm -rf "$BALAUR_DATA_DIR"
    # Nor the developer's keychain: a session's secrets go to a file in the
    # run's own data, unless the caller named stand-ins of their own.
    if [ -z "$stand_ins" ]; then
      mkdir -p "$BALAUR_DATA_DIR"
      printf '{ "secrets.backend": "file" }\n' >"$BALAUR_DATA_DIR/stand_ins.json"
      export BALAUR_STAND_INS="$BALAUR_DATA_DIR/stand_ins.json"
    fi
    if [ -n "$clip" ]; then
      capture=$out/$tag-frames
      overlay=(--state input)
    fi
    # The memory goes into the copy, where the script may write, and back.
    memory=$copy/monkey_memory.json
    if [ -n "$game" ]; then
      game_copy "$copy" "$seed" "$capture" "$memory"
      [ -f "$kept" ] && cp "$kept" "$memory"
      (cd "$copy" && perl -e 'alarm shift; exec @ARGV' "$seconds" "$bin" run . --offscreen \
        --frames "$frames" --shot "$out/$tag.png" --scene monkey/scene.toml --monkey \
        --fixed-tick --record "$out/$tag.replay") >"$out/$tag.log" 2>&1
    else
      cp -R "examples/$example" "$copy"
      mkdir -p "$copy/editor"
      monkey_script "$seed" "$capture" "$memory" >"$copy/editor/monkey.bs"
      [ -f "$kept" ] && cp "$kept" "$memory"
      perl -e 'alarm shift; exec @ARGV' "$seconds" "$bin" edit "$copy" --offscreen \
        --frames "$frames" --shot "$out/$tag.png" --monkey ${overlay[@]+"${overlay[@]}"} >"$out/$tag.log" 2>&1
    fi
    rc=$?
    [ -f "$memory" ] && cp "$memory" "$kept"
    if [ -n "$capture" ] && [ -d "$capture" ] && command -v ffmpeg >/dev/null; then
      ffmpeg -y -loglevel error -framerate 15 -pattern_type glob -i "$capture/*.png" \
        -vf "scale=trunc(iw/4)*2:trunc(ih/4)*2" -pix_fmt yuv420p "$out/$tag.mp4" && rm -rf "$capture"
    fi
    plain=$(sed $'s/\x1b\\[[0-9;]*m//g' "$out/$tag.log")
    # The last coverage the run said: "monkey: coverage 41% (52 of 126 ...".
    last=$(grep -o 'monkey: coverage [0-9]*% ([0-9]* of [0-9]*' <<<"$plain" | tail -1)
    coverage=$(awk '{print $3}' <<<"$last")
    done_count=$(awk '{gsub(/\(/,""); print $4}' <<<"$last")
    why=
    # 142 is the alarm: the run was still going when its time was up.
    [ "$rc" -eq 142 ] && why="hung past ${seconds}s"
    [ -z "$why" ] && [ "$rc" -ne 0 ] && why="exited $rc"
    [ -z "$why" ] && grep -qE '\bERROR\b|\bWARN\b|panicked at' <<<"$plain" && why="logged an error or a warning"
    # A run that fed nothing passed nothing: the script reports as it goes.
    [ -z "$why" ] && ! grep -q 'monkey: frame' <<<"$plain" && why="the monkey never ran"
    # Each alert after the press it is about; one whose press reached a
    # held-back call (a link, a dialog, another project) is not the UI's fault.
    awk '/monkey: frame [0-9]+ pressed /{held=0} /held back /{held=1}
      /monkey: (no response|slow|out of reach):/{sub(/.*monkey: /,""); print (held ? "held back, " : "") $0}' \
      <<<"$plain" >"$out/$tag.alerts"
    alerts=$(grep -vc '^held back, ' "$out/$tag.alerts")
    [ -z "$why" ] && [ -n "$strict" ] && [ "$alerts" -gt 0 ] && why="$alerts presses nothing answered in time"
    # A recording plays back only on the project it names, the copy.
    if [ -n "$game" ] && { [ -n "$why" ] || [ -n "$keep" ]; }; then
      echo "kept $copy for $out/$tag.replay" >>"$out/$tag.log"
    else
      rm -rf "$copy"
    fi
    if [ -n "$why" ]; then
      echo "FAILED: $why ($out/$tag.log)"
      failed+=("$tag")
    else
      pressed=$(grep -c 'monkey: frame [0-9]* pressed ' <<<"$plain")
      distinct=$(grep -o 'monkey: frame [0-9]* pressed [^ ]*' <<<"$plain" | awk '{print $5}' | sort -u | wc -l | tr -d ' ')
      echo "ok, $pressed presses of $distinct widgets, $alerts alerts, ${coverage:-no} coverage ($out/$tag.alerts)"
    fi
    if [ -n "$until_done" ]; then
      [ -n "$why" ] && break
      done_now=${done_count:-0}
      if [ "$done_now" -gt "$best" ]; then best=$done_now idle=0; else idle=$((idle + 1)); fi
      [ "${coverage%\%}" = 100 ] && break
      [ "$idle" -ge 3 ] && break
      [ "$runs" -ge "$max_runs" ] && break
    fi
  done
done

if [ ${#failed[@]} -gt 0 ]; then
  printf '%d failed: %s\n' "${#failed[@]}" "${failed[*]}"
  exit 1
fi
