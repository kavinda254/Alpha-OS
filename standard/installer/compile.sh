#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
dir=$(mktemp -d)
/usr/lib/qt6/libexec/moc $(pkg-config --cflags Qt6Widgets Qt6Qml) progress.cpp -o "$dir/progress.moc"
g++ -std=c++17 -shared -fPIC -O2 -I"$dir" progress.cpp -o "$1" $(pkg-config --cflags --libs Qt6Widgets Qt6Qml) -ldl
