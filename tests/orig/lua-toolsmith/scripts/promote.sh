#!/bin/bash
# promote.sh <tool.lua> "<one-line description>" "<usage example>"
# Checks a scratch Lua tool (hlcheck on tool + its name_test.lua, then run the test) and promotes it to the shared
# tools folder ($LC_TOOLS_SHARED, default ~/lc-tools/shared) with one INDEX.md line. Never deletes: an existing
# tool of the same name is kept as name.lua.bak-<time>. Exit 0 = promoted, non-zero = refused (nothing copied).
set -u
HERE="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
HLCHECK="$HERE/../../lua-checks/scripts/hlcheck.lua"
[ -f "$HLCHECK" ] || HLCHECK="$HERE/../../../../lc-skills/skills/lua-checks/scripts/hlcheck.lua"
SHARED="${LC_TOOLS_SHARED:-$HOME/lc-tools/shared}"
tool="${1:-}"; desc="${2:-}"; usage="${3:-}"
if [ -z "$tool" ] || [ -z "$desc" ] || [ -z "$usage" ]; then
  echo 'usage: promote.sh <tool.lua> "<one-line description>" "<usage example>"' >&2; exit 2
fi
[ -f "$tool" ] || { echo "REFUSED: $tool not found" >&2; exit 2; }
case "$desc$usage" in *'|'*|*$'\n'*) echo "REFUSED: description/usage must be one line without '|'" >&2; exit 2;; esac
dir="$(cd "$(dirname "$tool")" && pwd)"; base="$(basename "$tool")"; name="${base%.lua}"
test_file="$dir/${name}_test.lua"
[ -f "$test_file" ] || { echo "REFUSED: missing $test_file (write tests first)" >&2; exit 3; }
[ -f "$HLCHECK" ] || { echo "REFUSED: hlcheck.lua not found" >&2; exit 4; }
luajit "$HLCHECK" "$dir/$base" "$test_file" || { echo "REFUSED: hlcheck did not pass" >&2; exit 5; }
( cd "$dir" && luajit "$test_file" ) || { echo "REFUSED: $test_file failed" >&2; exit 6; }
mkdir -p "$SHARED"
stamp="$(date +%Y%m%d-%H%M%S)"
for f in "$base" "${name}_test.lua"; do
  [ -e "$SHARED/$f" ] && cp -p "$SHARED/$f" "$SHARED/$f.bak-$stamp"
  cp "$dir/$f" "$SHARED/$f"
done
idx="$SHARED/INDEX.md"
[ -f "$idx" ] || printf '# Shared Lua tools (name | what it does | usage)\n' > "$idx"
if grep -q "^$base |" "$idx"; then
  cp -p "$idx" "$idx.bak-$stamp"
  grep -v "^$base |" "$idx.bak-$stamp" > "$idx"
fi
echo "$base | $desc | $usage" >> "$idx"
echo "PROMOTED $base -> $SHARED"
