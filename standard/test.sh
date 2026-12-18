#!/usr/bin/env bash
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1
bash -n standard/build.sh
bash -n standard/verify-desktop.sh
for dir in standard/power standard/tools standard/experience; do
  python3 -m unittest discover -s "$dir" -v
done
