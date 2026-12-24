#!/bin/bash
# Build rattle_toolsmith as an unproved native binary with a C image (FFI).
# rattle-run cannot link foreign calls, so this is the documented manual path:
#   object --baseline -> imports.o -> gcc image -> rattle link --image
set -euo pipefail
ROOT=$(cd "$(dirname "$0")" && pwd)
T=/opt/rattleup/toolchain/root/bazel-out/k8-fastbuild/bin/library
CR=core,os,access,heap,global,alloc,std
OUT=${1:-$ROOT/rattle_toolsmith}
W=$ROOT/build-tmp
mkdir -p "$W"
cd /opt/rattleup/toolchain/root
args=()
for c in core access alloc os std; do
  args+=(--interface "$T/$c/$c.rti" --codegen-interface "$T/$c/$c.rtc")
done
rattle object --baseline --crate-name rattle_toolsmith --library-crates "$CR" --threads 4 \
  --output "$W/app.rto" "${args[@]}" "$ROOT/src/main.rs"
rattle imports --crate-name rattle_toolsmith --output "$W/imports.o" "$W/app.rto"
gcc -no-pie "$W/imports.o" -o "$W/image"
objs=("$W/app.rto")
for c in core os access heap global alloc std; do
  [ -f "$T/$c/$c.rto" ] && objs+=("$T/$c/$c.rto")
done
rattle link --unproved --crate-name rattle_toolsmith --output "$OUT.new" --image "$W/image" "${objs[@]}"
chmod +x "$OUT.new"
mv "$OUT.new" "$OUT"
echo "built $OUT ($(stat -c%s "$OUT") bytes)"
