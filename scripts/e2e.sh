#!/usr/bin/env bash
# End to end over the example projects, five ways, because they fail
# independently:
#   run     dev mode, straight from the sources
#   export  twice; the two packs must come out byte-identical
#   play    the exported pack, with no sources and no compiler present
#   edit    open it in the editor, which is itself a Balaur project
#   render  the game and the editor surface-less, on a real GPU
# A script error is logged, not fatal, so every step reads the log too.
set -euo pipefail
cd "$(dirname "$0")/.."

out_dir=${1:-target/e2e}
shift || true
# Named examples only, the way showcase.sh and uiaudit.sh take theirs, so one
# broken example is a thirty-second loop rather than the whole pipeline.
only=("$@")
mkdir -p "$out_dir"

# Each run's saves, logs and editor preferences, under the output folder: a
# self-test rewrites the preferences, and they are not the developer's own.
export BALAUR_DATA_DIR="$(cd "$out_dir" && pwd)/data"
rm -rf "$BALAUR_DATA_DIR"

# Built once, then run directly: `cargo run` takes the build lock on every call.
# Built without the renderer, `--offscreen` runs headless and checks nothing.
# `BALAUR_BIN` names one already built, as uiaudit.sh and views.sh take it.
if [ -n "${BALAUR_BIN:-}" ]; then
  built=${BALAUR_BIN%.exe}
else
  cargo editor -q
  built=${CARGO_TARGET_DIR:-target}/debug/balaur
fi
# A copy of its own: another build writing target/debug/balaur mid-run would
# swap the binary under every step still to come.
exe=
[ -f "$built.exe" ] && exe=.exe
bin="$out_dir/bin/balaur$exe"
mkdir -p "$out_dir/bin"
cp "$built$exe" "$bin"
balaur() { "$bin" "$@"; }

# Linux has sha256sum, macOS has shasum, Git Bash on Windows has both.
sha() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

# `BALAUR_E2E_KEEP_GOING=1` is a survey: a failure is listed and the run goes
# on, so one broken example does not hide the ones after it.
keep_going=${BALAUR_E2E_KEEP_GOING:-0}
failures=()
fail() {
  printf '::error::%s\n' "$1"
  [ "$keep_going" = 1 ] || exit 1
  failures+=("$1")
}

# What a step prints once it is through: a survey's failed step must not say ok.
told=0
ok() {
  if [ ${#failures[@]} -gt "$told" ]; then
    told=${#failures[@]}
    printf 'FAILED\n'
  else
    printf 'ok%s\n' "${1:+ $1}"
  fi
}

# Hold a run to both bars: a clean exit and a clean log.
check_run() { # check_run <label> <rc> <output>
  local label=$1 rc=$2 out=$3
  if [ "$rc" -ne 0 ]; then
    printf '%s\n' "$out" | tail -20
    fail "$label exited $rc"
  fi
  if grep -q 'ERROR' <<<"$out"; then
    # The lines after too: a script error's message and location follow the
    # ERROR line on lines of their own, and the first line alone says nothing.
    grep -A 12 'ERROR' <<<"$out" | head -40
    fail "$label logged errors"
  fi
  # A warning fails too, but for one a self-test provoked on purpose and named
  # first (`expect_warning` in editor/scripts/selftest.bs).
  local warned expected
  warned=$(grep -E '\bWARN\b' <<<"$out" || true)
  while IFS= read -r expected; do
    [ -n "$expected" ] && warned=$(grep -vF -- "$expected" <<<"$warned" || true)
  done < <(sed -n $'s/\x1b\\[[0-9;]*m//g; s/.*selftest expects the warning: //p' <<<"$out")
  if [ -n "$warned" ]; then
    printf '%s\n' "$warned" | head -20
    fail "$label logged warnings"
  fi
}

step() { # step <label> <balaur args...>
  local label=$1
  shift
  local out rc
  set +e
  out=$(balaur "$@" 2>&1)
  rc=$?
  set -e
  check_run "$label" "$rc" "$out"
}

# What run_offscreen logs before its first frame. A binary built without the
# window feature takes `--offscreen` and runs headless anyway, so a step that
# only read the exit code would pass while rendering nothing.
RENDERED='rendering .* offscreen at'

render_step() { # render_step <label> <balaur args...>
  local label=$1
  shift
  local out rc
  set +e
  out=$(balaur "$@" 2>&1)
  rc=$?
  set -e
  check_run "$label" "$rc" "$out"
  grep -qE "$RENDERED" <<<"$out" ||
    fail "$label rendered nothing: this balaur was built with no window feature"
}

# An invariant the log states but does not call an error: every editor
# document node must resolve to a node in the engine mirror.
UNRESOLVED='did not resolve in the mirror'

# What a state that ran leaves in the log. See the check at the end of edit_step.
RAN='selftest ok|script: .*skip|script: showcase '

# The states run in one launch per example. Opening the project is checked on
# its own first: the game loaded, its scene mirrored, every node resolved and
# its assets rebound.
EXAMPLE_STATES=(
  test:undo test:rename test:autosave       # the history, renaming, writing
  test:disk_changed                         # a file changed under a code buffer
  test:cached_reads                         # a read kept until the watcher names its file
  test:nested_files                         # scenes and scripts in subfolders are listed
  test:docs                                 # the centre's tabs, opened and closed
  test:scene_on_disk                        # the open scene follows its file, edits kept
  test:manifest_on_disk                     # project.toml edited by hand is taken up
  test:focus                                # the shell folds round the code
  test:fold                                 # a dock folded and opened keeps its tabs
  test:rig test:populate                    # a bone grown and keyed; a multimesh
  test:record                               # a bone turned with Record lit, keyed, undone
  test:state_machine                        # a state and a transition, undone
  test:machine_graph test:machine_pick      # the graph's boxes and arrows; a pick in the inspector
  test:machine_nested test:machine_live     # a nested level; the running state lit
  test:marks                                # the outliner's script, eye and lock
  test:polygons test:weights test:bone_map test:ragdoll  # Polygon tool, rig
  test:rig_sprite                           # a sprite cut, rigged, weighted, posed
  test:physics test:recipes test:change_types  # the Physics panel's rows
  test:assets test:picking test:camera      # the dock, an aimed pick, the mouse
  test:script_props test:composite_props    # exported script properties
  test:record_assets                        # a material edited under its row
  test:inspector_search                     # a search leaves the rows it names
  test:system_fonts                         # an installed face copied in
  test:font_catalogue                       # a catalogue family fetched in
  test:instances test:placing test:selection  # prefabs, the selection set
  test:recordings                           # a play session replayed to its digest
  test:import_job                           # last: it writes into the project
)

# The examples EXAMPLE_STATES run on: between them every state finds what it
# needs (a rig, a polygon, a 3D shape, an instance), and elsewhere most skip.
STATES_ON=(angrynerds hello objects rig)

# The editor's own states, run once rather than once per example: they drive
# the editor and not the project under it.
EDITOR_STATES=(
  test:timings                              # first: it reads the frame before
  test:layout test:picker test:every_node   # the centre; the node picker
  test:rail                                 # each tool mark, clicked
  test:tiles "show:input,input@90"          # Tiles; a showcase, ninety frames
  test:tiles_cells                          # a map kept in a .cells file, painted
  test:plugin_docks                         # scripts/plugins/counter.bs
  test:clipboard test:script_paths          # copy, paste; Assets' file verbs
  test:profiler                            # scripts rebuilt with counters
  test:theme_switch test:theme_editing      # light and back; a theme diff
  test:sheet_close test:settings test:export_runtime
  test:drop test:events                     # drag-in; the Events view
  test:library test:rows test:controls test:camera_document test:warnings
  test:inspector_rows                       # a row's edit, its log, the window
  test:asset_rows                           # an asset's rows, by their own controls
  test:asset_docs test:game_theme           # each asset's editor; a game's theme file
  test:plugin_asset_editor                  # a .csv in a plugin's own editor
  test:card_pictures                        # a material's card, drawn and redrawn
  test:manager                              # a project made, listed and forgotten
  test:pen                                  # anchors, a handle, its asset
  test:mesh_preview test:path3d             # a mesh definition previewed; the 3D Pen
  test:heightfield test:voxels              # the surface brush; cells on a face
  test:skeleton_profile                     # bones at rest; the Bone map's profile
  test:input_map test:translations          # project data as tables
  test:transport test:timeline_play         # the play bar; a clip played, the scene held
  test:clips test:keys test:tracks          # the Timeline's clips, keys and lanes
  test:time_view test:anim_library test:curves  # zoom, frames; a library file; curves, onion
  test:tools test:lint test:event_map       # the code pane's answers; Problems
  test:palette test:commands test:panels    # the palette; its chords; the menu's panels
  test:imports                              # Import
  test:deselect test:viewport_clicks        # nothing selected; a click on the stage
  test:gestures                             # two fingers: a pinch and a drag
  test:picture                              # the scene drawn by a second run
)

# The render and editor steps, off where a runner finishes neither: both want
# a device, and the Windows runner exits 122 on each. Not a platform check --
# a Windows developer with a GPU still gets them.
gpu=${BALAUR_E2E_GPU:-1}

# Offscreen on a Linux runner with no display, or wherever
# `BALAUR_E2E_OFFSCREEN=--offscreen` asks; a scalar, which bash 3.2 allows empty.
offscreen=${BALAUR_E2E_OFFSCREEN:-}
if [ "$(uname)" = Linux ] && [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_DISPLAY:-}" ]; then
  offscreen=--offscreen
fi

edit_step() { # edit_step <label> <project> [state]
  local label=$1 project=$2 state=${3:-} out rc
  set +e
  if [ -n "$state" ]; then
    out=$(balaur edit "$project" ${offscreen:+"$offscreen"} --frames 90 --state "$state" 2>&1)
  else
    out=$(balaur edit "$project" ${offscreen:+"$offscreen"} --frames 90 2>&1)
  fi
  rc=$?
  set -e
  check_run "$label" "$rc" "$out"
  if grep -q "$UNRESOLVED" <<<"$out"; then
    grep -E "no mirror node|$UNRESOLVED" <<<"$out" | head -5
    fail "$label: the editor could not resolve every node of the scene"
  fi
  # A state that logs nothing ran nothing, and logged no error either: a check
  # passing, a skip saying why, or a showcase saying what it plays. Uncoloured
  # first: the log paints `script` and its colon apart, so no skip matched.
  local plain
  plain=$(sed $'s/\x1b\\[[0-9;]*m//g' <<<"$out")
  if [ -n "$state" ] && ! grep -qE "$RAN" <<<"$plain"; then
    printf '%s\n' "$out" | tail -10
    fail "$label: the state ran nothing, so it asserted nothing"
  fi
}

# One state's stretch of a suite's log: from its `suite: start` line to its
# `suite: done` line, or to the end when it never finished.
suite_part() { # suite_part <token> <log>
  awk -v want="$1" '
    /suite: start / { cur = $0; sub(/.*suite: start /, "", cur); on = (cur == want) }
    on { print }
    /suite: done / { d = $0; sub(/.*suite: done /, "", d); sub(/ after .*/, "", d); if (d == want) on = 0 }
  ' <<<"$2"
}

# Several states in one launch (`editor/scripts/suite.bs`), on a copy since
# some write into the project. Each state's stretch of the log is held to what
# `edit_step` holds a whole run to; the stretch before the first is the open.
suite_step() { # suite_step <label> <project> <state>...
  local label=$1 copy="$out_dir/edited/$(basename "${2%/}")"
  rm -rf "$copy"
  mkdir -p "$(dirname "$copy")"
  cp -R "${2%/}" "$copy"
  shift 2
  # The plugin seam's worked example, a plugin of the project for the run
  # that tests it: the editor itself ships no demo dock.
  case " $* " in
    *" test:plugin_docks "*)
      mkdir -p "$copy/editor"
      cp scripts/plugins/counter.bs "$copy/editor/"
      ;;
  esac
  local list="" state
  for state in "$@"; do
    list+="${list:++}$(tr ',' '&' <<<"$state")"
  done
  local out rc plain part token
  set +e
  out=$(balaur edit "$copy" ${offscreen:+"$offscreen"} --frames 100000 --state "suite:$list" 2>&1)
  rc=$?
  set -e
  rm -rf "$copy"
  plain=$(sed $'s/\x1b\\[[0-9;]*m//g' <<<"$out")
  if [ "$rc" -ne 0 ]; then
    printf '%s\n' "$plain" | tail -20
    fail "$label exited $rc"
  fi
  check_run "$label: open" 0 "$(sed '/suite: start /,$d' <<<"$plain")"
  for state in "$@"; do
    token=$(tr ',' '&' <<<"$state")
    part=$(suite_part "$token" "$plain")
    printf '  %-26s' "$state"
    [ -n "$part" ] || fail "$label: $state never started"
    check_run "$label: $state" 0 "$part"
    if grep -q "$UNRESOLVED" <<<"$part"; then
      grep -E "no mirror node|$UNRESOLVED" <<<"$part" | head -5
      fail "$label: $state: the editor could not resolve every node of the scene"
    fi
    grep -qE "$RAN" <<<"$part" || {
      printf '%s\n' "$part" | tail -10
      fail "$label: $state: the state ran nothing, so it asserted nothing"
    }
    grep -qF "suite: done $token " <<<"$part" || fail "$label: $state did not finish"
    ok
  done
}

# The editor is a Balaur project, and so are the library it copies from and
# each template. A template is checked as the project `balaur new` makes of
# it: a scene holding braces only `new` fills does not load as it stands.
printf '== editor\n'
for project in editor editor/library editor/library/templates/*/; do
  printf '  check %-38s' "$project"
  root=$project
  case $project in
    editor/library/templates/*)
      root=$out_dir/templates/$(basename "$project")
      step "new $project" new "$root" --template "$(basename "$project")"
      ;;
  esac
  step "check $project" check "$root" --strict
  ok
done

# `EDITOR_STATES` on the first example, after the start screen, which needs a
# folder with no project and so is a launch of its own.
editor_states() {
  local ex=$1 name
  name=$(basename "${ex%/}")
  printf '\n== editor states (on %s)\n' "$name"

  # A folder with no manifest opens the start screen, over a hidden shell.
  printf '  start ... '
  mkdir -p "$out_dir/no-project"
  edit_step "start screen" "$out_dir/no-project" test:start_screen
  ok

  suite_step "$name: editor states" "$ex" "${EDITOR_STATES[@]}"
}

for ex in examples/*/; do
  name=$(basename "$ex")
  if [ ${#only[@]} -gt 0 ]; then
    want=0
    for pick in "${only[@]}"; do [ "$pick" = "$name" ] && want=1; done
    [ $want -eq 1 ] || continue
  fi
  printf '\n== %s\n' "$name"

  # A directory under examples/ that is not a Balaur project is a scaffold in
  # progress, not a failure — but say so out loud, because an example that
  # *lost* its project.toml would otherwise vanish from this run without a word.
  if [ ! -f "$ex/project.toml" ]; then
    printf '  skipped (no project.toml)\n'
    continue
  fi

  # The editor's Problems list, headless: every script a scene attaches,
  # compiled. Cheaper than running one, and it names the file and the line.
  # `--strict` so a new warning fails here rather than sitting in the output.
  if [ -z "${states_on:-}" ]; then
    states_on=$ex
  fi

  printf '  check ...  '
  step "$name: check" check "$ex" --strict
  ok

  printf '  run ...    '
  step "$name: run" run "$ex" --headless --frames 120
  ok

  # Two separate processes on purpose: a pack written in hash order is stable
  # within one process and differs in the next, and only two processes
  # exporting the same sources show it.
  printf '  export ... '
  step "$name: export" export "$ex" -o "$out_dir/$name.bpak"
  step "$name: re-export" export "$ex" -o "$out_dir/$name.again.bpak"
  first=$(sha "$out_dir/$name.bpak")
  again=$(sha "$out_dir/$name.again.bpak")
  [ "$first" = "$again" ] ||
    fail "$name: two exports of the same sources differ ($first vs $again)"
  ok "${first:0:16}"

  printf '  play ...   '
  step "$name: play" play "$out_dir/$name.bpak" --frames 120
  ok

  # The GPU, which every step above skips: a texture the backend cannot bind,
  # a shader it rejects, a material with no pipeline. The editor renders too,
  # because its own docks and gizmos are where a reader meets a warning.
  if [ "$gpu" != 1 ]; then
    printf '  render ... skipped, and the editor steps with it (BALAUR_E2E_GPU=0)\n'
    continue
  fi

  printf '  render ... '
  render_step "$name: render" run "$ex" --offscreen --frames 120
  render_step "$name: render in the editor" edit "$ex" --offscreen --frames 90
  ok

  # The editor's own assertions, which log an ERROR on failure, in one launch;
  # an example named on the command line runs them too.
  states_here=${#only[@]}
  for pick in "${STATES_ON[@]}"; do [ "$pick" = "$name" ] && states_here=1; done
  if [ "$states_here" -gt 0 ]; then
    suite_step "$name" "$ex" "${EXAMPLE_STATES[@]}"
  fi
done

if [ "$gpu" = 1 ] && [ -n "${states_on:-}" ]; then
  editor_states "$states_on"
fi

# Games kept beside this checkout, held to an example's first two gates: the
# first app built on the engine has to build on every change to it.
if [ ${#only[@]} -eq 0 ]; then
  for project in ${BALAUR_E2E_PROJECTS-../polyglot-pirates-app}; do
    [ -f "$project/project.toml" ] || continue
    name=$(basename "$project")
    printf '\n== %s\n' "$name"
    printf '  check ...  '
    step "$name: check" check "$project" --strict
    ok
    printf '  run ...    '
    step "$name: run" run "$project" --headless --frames 120
    ok
  done
fi

if [ ${#failures[@]} -gt 0 ]; then
  printf '\n%d failed:\n' "${#failures[@]}"
  printf '  %s\n' "${failures[@]}"
  exit 1
fi
