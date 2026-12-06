#!/bin/sh
# Upload the artifact at /in to a store. The counterpart to sign.sh, in the
# same container and for the same reason: it holds a customer's credential
# and runs none of their code.
#
#   /in /creds /work as sign.sh · PUBLISH_STORE · PUBLISH_ARTIFACT ·
#   PUBLISH_TARGET · PUBLISH_VERSION, optional; Steam's /in/app_build.vdf.
# docker/README.md has the contract. Exit status is the verdict.
set -eu

log() { printf '%s\n' "$*"; }
fail() { printf '%s\n' "error: $*" >&2; exit 1; }
need() { for n in "$@"; do [ -s "/creds/$n" ] || fail "missing credential: $n"; done; }

# Why steamcmd stopped, from its output in $1 and its exit status $2: its
# last FAILED or ERROR line, and a new config.vdf only when that is the login.
steam_refusal() {
  said=$(tr '\r' '\n' <"$1" | grep -iE 'failed|error|steam guard|two-factor|cached credentials' \
    | tail -n 1 | sed 's/^[[:space:]]*//; s/[[:space:]]*$//')
  case "$said" in
    *"Invalid Password"*|*"Logon Denied"*|*[Ss]"team Guard"*|*[Tt]"wo-factor"*|*"Cached credentials"*)
      printf 'Steam refused the login (%s): sign the builder account in again and upload its new config.vdf' "$said" ;;
    "")
      last=$(tr '\r' '\n' <"$1" | grep -v '^[[:space:]]*$' | tail -n 1)
      if grep -q 'Logging in user' "$1"; then
        printf 'steamcmd exited %s after logging in; its last line: %s' "$2" "$last"
      else
        printf 'steamcmd exited %s before logging in; its last line: %s' "$2" "${last:-none}"
      fi ;;
    *) printf 'Steam refused the upload: %s' "$said" ;;
  esac
}

: "${PUBLISH_STORE:?PUBLISH_STORE is required}"
: "${PUBLISH_ARTIFACT:?PUBLISH_ARTIFACT is required}"
: "${PUBLISH_TARGET:?PUBLISH_TARGET is required}"

IN="/in/${PUBLISH_ARTIFACT}"
[ -f "$IN" ] || fail "no artifact at ${IN}"
[ -d /creds ] || fail "no credentials mounted at /creds"
[ -w /work ] || fail "/work is not writable by uid $(id -u); mount it as --tmpfs /work:rw,exec,mode=1777"

# butler keeps its config and temp files under $HOME; the root is read-only.
export HOME=/work TMPDIR=/work

case "$PUBLISH_STORE" in
  itch)
    need itch_api_key
    # The key through the environment butler documents, never an argument.
    BUTLER_API_KEY=$(tr -d '\r\n' </creds/itch_api_key)
    export BUTLER_API_KEY

    # A zip is pushed as itself: butler unpacks it, which puts a web build's
    # index.html at the channel's root. Anything else is pushed as one file
    # inside a directory, so an .apk is never mistaken for an archive.
    case "$PUBLISH_ARTIFACT" in
      *.zip) what="$IN" ;;
      *) mkdir -p /work/upload && cp "$IN" /work/upload/ && what=/work/upload ;;
    esac

    set -- push "$what" "$PUBLISH_TARGET"
    [ -n "${PUBLISH_VERSION:-}" ] && set -- "$@" --userversion "$PUBLISH_VERSION"

    log "==> butler push ${PUBLISH_ARTIFACT} -> ${PUBLISH_TARGET}"
    butler "$@" || fail "butler refused the upload"
    ;;
  play)
    need play_service_account
    # Four JSON calls and an RS256 signature are a script, not a dependency;
    # the key file's path is the argument, never its bytes.
    log "==> play upload ${PUBLISH_ARTIFACT} -> ${PUBLISH_TARGET}"
    balaur-publish-play "$IN" "$PUBLISH_TARGET" /creds/play_service_account \
      || fail "Play refused the upload"
    ;;
  appstore)
    need apple_issuer_id apple_key_id apple_private_key
    # The .ipa, or a Mac App Store .pkg, names its own app and versions, so
    # PUBLISH_TARGET is only what the caller wrote on its row; the
    # credentials are notarisation's.
    log "==> app store connect upload ${PUBLISH_ARTIFACT}"
    balaur-publish-appstore "$IN" /creds || fail "App Store Connect refused the upload"
    ;;
  steam)
    need steam_account steam_config_vdf
    [ -s /in/app_build.vdf ] || fail "no app_build.vdf beside the artifact"
    account=$(tr -d '\r\n' </creds/steam_account)

    # steamcmd updates itself where it is installed, and the root is
    # read-only: it runs from a copy in /work.
    cp -a /opt/steamcmd /work/steamcmd || fail "could not stage steamcmd"
    # A 32-bit x86 program: on an Arm host, under qemu, through the hook
    # steamcmd.sh runs its binary with.
    case "$(uname -m)" in
      aarch64|arm64) export DEBUGGER=qemu-i386-static ;;
    esac

    # The login a machine that passed Steam Guard once kept: restored where
    # steamcmd reads it, so `+login <account>` needs no password and no code.
    for dir in /work/steamcmd/config /work/Steam/config; do
      mkdir -p "$dir" && cp /creds/steam_config_vdf "$dir/config.vdf" && chmod 600 "$dir/config.vdf" \
        || fail "could not restore config.vdf"
    done

    # The depot's content is the export as it is: a zip unpacked, the
    # executable at the root (or the .app), and anything else as one file.
    mkdir -p /work/content /work/steam-output
    case "$PUBLISH_ARTIFACT" in
      *.zip) unzip -q "$IN" -d /work/content || fail "could not unpack ${PUBLISH_ARTIFACT}" ;;
      *) cp "$IN" /work/content/ && chmod +x "/work/content/${PUBLISH_ARTIFACT}" ;;
    esac

    log "==> steamcmd run_app_build ${PUBLISH_ARTIFACT} -> ${PUBLISH_TARGET}"
    # +@NoPromptForPassword: a config.vdf Steam refuses fails here
    # rather than waiting on a prompt nobody will answer. The output is kept
    # as well as shown, so the failure can quote steamcmd's own reason.
    echo 0 >/work/steamcmd.status
    { /work/steamcmd/steamcmd.sh +@ShutdownOnFailedCommand 1 +@NoPromptForPassword 1 \
        +login "$account" +run_app_build /in/app_build.vdf +quit 2>&1 \
        || echo $? >/work/steamcmd.status; } | tee /work/steamcmd.log
    status=$(cat /work/steamcmd.status)
    if [ "$status" -ne 0 ]; then
      tail -n 20 /work/steamcmd/logs/stderr.txt 2>/dev/null || true
      fail "$(steam_refusal /work/steamcmd.log "$status")"
    fi
    ;;
  *)
    fail "${PUBLISH_STORE} is not a store this container knows"
    ;;
esac

log "==> published ${PUBLISH_ARTIFACT} to ${PUBLISH_TARGET}"
