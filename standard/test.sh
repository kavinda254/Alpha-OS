#!/usr/bin/env bash
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1
bash -n standard/build.sh
bash -n standard/verify-desktop.sh
for script in standard/{android,runtimes,check-runtime,installer/compile}.sh; do bash -n "$script"; done
for dir in standard/power standard/tools standard/experience; do
  python3 -m unittest discover -s "$dir" -v
done
/usr/bin/python3 -B -m unittest discover -s native-apps/tests -v
