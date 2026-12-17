#!/usr/bin/env bash
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1
bash -n standard/build.sh
for dir in standard/power standard/tools; do
  python3 -m unittest discover -s "$dir" -v
done
