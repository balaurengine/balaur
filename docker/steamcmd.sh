#!/bin/sh
# steamcmd with the arguments given, as balaur-publish and CI start it: from a
# copy in /work, where it can update itself, the root being read-only.
set -eu

export HOME=/work TMPDIR=/work
mkdir -p /work/steamcmd
[ -x /work/steamcmd/steamcmd.sh ] || cp -a /opt/steamcmd/. /work/steamcmd/

exec /work/steamcmd/steamcmd.sh "$@"
