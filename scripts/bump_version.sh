#!/usr/bin/env bash
# Move the workspace to its next version, the step docs/RELEASING.md opens
# with. Writes the version and nothing else: `precommit.sh --bump` runs this,
# writes the generated docs and checks the lot. The tag stays yours.
#
# Usage: bump_version.sh [patch|minor|major]   patch by default
#        bump_version.sh --set 0.4.2           an exact version
#        bump_version.sh --dry-run [part]      print the move, write nothing
set -euo pipefail
cd "$(dirname "$0")/.."

part=patch
exact=""
dry=false
while [ $# -gt 0 ]; do
  case $1 in
    major | minor | patch) part=$1 ;;
    --set) exact=${2:?--set needs a version}; shift ;;
    --dry-run | -n) dry=true ;;
    -h | --help) sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) printf 'unknown argument: %s\n' "$1" >&2; exit 2 ;;
  esac
  shift
done

# The one bare `version =` under [workspace.package]; every crate inherits it.
current=$(awk '/^\[workspace\.package\]/{s=1;next} /^\[/{s=0} s&&/^version = /{gsub(/[",]/,"",$3);print $3;exit}' Cargo.toml)
[ -n "$current" ] || { printf 'no [workspace.package] version in Cargo.toml\n' >&2; exit 1; }

if [ -n "$exact" ]; then
  next=$exact
else
  # Where the next one goes from `0.2.0-alpha.1` is a judgement (the next
  # alpha, or the release it leads to), so a prerelease is moved by hand.
  if [[ $current == *-* ]]; then
    printf '%s is a prerelease; move it with --set\n' "$current" >&2
    exit 1
  fi
  IFS=. read -r major minor patch <<<"$current"
  case $part in
    major) next="$((major + 1)).0.0" ;;
    minor) next="$major.$((minor + 1)).0" ;;
    patch) next="$major.$minor.$((patch + 1))" ;;
  esac
fi

# release.sh compares the tag to this, so a malformed one fails in CI.
# The suffix is the channel the build is on (docs/RELEASING.md).
[[ $next =~ ^[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?$ ]] \
  || { printf 'not a version: %s\n' "$next" >&2; exit 1; }
[ "$next" != "$current" ] || { printf 'already at %s\n' "$current" >&2; exit 1; }

printf '%s -> %s\n' "$current" "$next"
if [ "$dry" = true ]; then
  printf '(dry run)\n'
  exit 0
fi

# A sibling is pinned by version as well as by path, for publishing, and cargo
# refuses the tree when the two disagree. extension_greeter and the VS Code
# extension sit outside the workspace and pin this engine's version too.
released=""
if git rev-parse -q --verify "refs/tags/v$current" >/dev/null; then released=yes; fi
python3 - "$current" "$next" "$released" <<'PY'
import re
import sys

current, next_, released = sys.argv[1:4]


def rewrite(path, fn):
    # Worked out before the file is opened to write, which empties it.
    text = fn(open(path).read())
    open(path, "w").write(text)


def in_section(text, header, fn):
    found = re.search(rf"\[{re.escape(header)}\][^\[]*", text).group(0)
    return text.replace(found, fn(found), 1)


def bump_cargo(text):
    text = in_section(
        text,
        "workspace.package",
        lambda s: s.replace(f'version = "{current}"', f'version = "{next_}"', 1),
    )
    return in_section(
        text,
        "workspace.dependencies",
        lambda s: pins(s),
    )


def pins(text):
    return re.sub(
        rf'(path = "[^"]*crates/[^"]+", version = ")({re.escape(current)})(")',
        rf"\g<1>{next_}\g<3>",
        text,
    )


rewrite("Cargo.toml", bump_cargo)
rewrite("examples/extension_greeter/Cargo.toml", pins)

# The VS Code marketplace takes no prerelease suffix, so the extension carries
# the release the workspace is working towards.
base, next_base = current.split("-")[0], next_.split("-")[0]
rewrite(
    "editors/code/package.json",
    lambda t: t.replace(f'"version": "{base}"', f'"version": "{next_base}"', 1),
)
# Its lockfile names it twice, among packages with versions of their own.
rewrite(
    "editors/code/package-lock.json",
    lambda t: re.sub(
        rf'("name": "balaur",\n\s*"version": "){re.escape(base)}"', rf'\g<1>{next_base}"', t
    ),
)

# The pages that tell a reader which release to name.
for page in ("docs/actions.md", "docker/README.md", ".github/actions/setup/action.yml"):
    rewrite(page, lambda t: re.sub(rf"\bv{re.escape(current)}(?![-.\d])", f"v{next_}", t))


def roadmap(text):
    text = text.replace(f"The engine is at **{current}**", f"The engine is at **{next_}**")
    # A version is published once it has its tag, so the one left behind joins
    # the list then and not before.
    if not released or f"`v{current}`" in text:
        return text
    text, found = re.subn(
        r"(`v[^`]+`) and (`v[^`]+`) are published",
        rf"\g<1>, \g<2> and `v{current}` are published",
        text,
        count=1,
    )
    if not found:
        sys.exit("docs/ROADMAP.md: no line saying which versions are published")
    return text


rewrite("docs/ROADMAP.md", roadmap)
PY

# Only the path dependencies move, so these are lockfile edits rather than
# dependency updates.
cargo update -w --quiet
# fuzz and extension_greeter are workspaces of their own, whose lockfiles name
# whichever of our crates they reach: the ones with no `source`.
for dir in examples/extension_greeter fuzz; do
  specs=()
  while IFS= read -r crate; do
    specs+=(-p "$crate")
  done < <(awk -v RS= '/name = "balaur/ && !/\nsource = / {gsub(/"/, "", $4); print $4}' "$dir/Cargo.lock")
  cargo update --quiet --manifest-path "$dir/Cargo.toml" "${specs[@]}"
done

# A lockfile added later, or one cargo left alone, fails here and not in CI.
stale=$(git ls-files '*Cargo.lock' | while IFS= read -r lock; do
  awk -v RS= -v lock="$lock" -v old="version = \"$current\"" \
    '/name = "balaur/ && !/\nsource = / && index($0, old) {gsub(/"/, "", $4); print lock ": " $4}' "$lock"
done)
[ -z "$stale" ] || { printf 'still at %s:\n%s\n' "$current" "$stale" >&2; exit 1; }

printf '\nwrote Cargo.toml, Cargo.lock, editors/code/package{,-lock}.json,\n'
printf 'examples/extension_greeter/{Cargo.toml,Cargo.lock}, fuzz/Cargo.lock and the\npages naming it\n'
cat <<EOF

next, per docs/RELEASING.md:
  docs/ROADMAP.md            rewrite the rows this version finished
  python3 scripts/gen_docs.py   (precommit.sh --bump runs this one)
  git commit, push, wait for green
  publish a release on GitHub tagged v$next; CI attaches the files
EOF
