#!/usr/bin/env bash
set -euo pipefail
if [ "$RUNNER_OS" = Linux ] && [ "$(id -u)" = 0 ]; then
  apt-get install -y --no-install-recommends python3-cryptography
  python=python3
else
  python3 -m venv "$RUNNER_TEMP"/runtime-env
  python="$RUNNER_TEMP"/runtime-env/bin/python
  if [ "$RUNNER_OS" = Windows ]; then python="$RUNNER_TEMP"/runtime-env/Scripts/python.exe; fi
  "$python" -m pip install --only-binary=:all: cryptography
fi
echo "RUNTIME_PYTHON=$python" >> "$GITHUB_ENV"
"$python" -c 'import os, pathlib; p = pathlib.Path(os.environ["RUNNER_TEMP"]) / "layout"; p.write_bytes(os.urandom(128)); print("BALAUR_TEMPLATE_LAYOUT=" + str(p))' >> "$GITHUB_ENV"
