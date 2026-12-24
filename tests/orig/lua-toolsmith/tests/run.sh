#!/bin/bash
# Tests promote.sh in a temp shared folder (never touches the real ~/lc-tools). Prints "N passed, M failed".
set -u
cd "$(dirname "$0")/.."
export LC_TOOLS_SHARED="$(mktemp -d)/shared"
P=0; F=0
ok() { P=$((P+1)); echo "ok   $1"; }
bad() { F=$((F+1)); echo "FAIL $1"; }
FX=tests/fixtures
if bash scripts/promote.sh $FX/good/wordcount.lua "counts words in text" "luajit wordcount.lua file" >/dev/null 2>&1 \
   && [ -f "$LC_TOOLS_SHARED/wordcount.lua" ] && [ -f "$LC_TOOLS_SHARED/wordcount_test.lua" ] \
   && grep -q '^wordcount.lua | counts words in text | luajit wordcount.lua file$' "$LC_TOOLS_SHARED/INDEX.md"; then ok "good tool promoted + indexed"; else bad "good tool promoted + indexed"; fi
if bash scripts/promote.sh $FX/good/wordcount.lua "counts words, v2" "luajit wordcount.lua f" >/dev/null 2>&1 \
   && [ "$(grep -c '^wordcount.lua |' "$LC_TOOLS_SHARED/INDEX.md")" = "1" ] \
   && ls "$LC_TOOLS_SHARED"/wordcount.lua.bak-* >/dev/null 2>&1; then ok "re-promote replaces index line, keeps .bak"; else bad "re-promote replaces index line, keeps .bak"; fi
if bash scripts/promote.sh $FX/bad/usesgoto.lua "x" "y" >/dev/null 2>&1; then bad "goto tool refused"; elif [ ! -e "$LC_TOOLS_SHARED/usesgoto.lua" ]; then ok "goto tool refused, nothing copied"; else bad "goto tool refused, nothing copied"; fi
cp $FX/good/wordcount.lua /tmp/lc_ts_notest_$$.lua
if bash scripts/promote.sh /tmp/lc_ts_notest_$$.lua "x" "y" >/dev/null 2>&1; then bad "missing test refused"; else ok "missing test refused"; fi
if bash scripts/promote.sh $FX/good/wordcount.lua "bad|pipe" "y" >/dev/null 2>&1; then bad "pipe in description refused"; else ok "pipe in description refused"; fi
echo "$P passed, $F failed"
[ "$F" = "0" ]
