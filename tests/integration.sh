#!/bin/bash
# Integration test: copy the sibling rattle-harness to a temp dir, wire in integration/tool_cmd.rs
# (mod line + dispatch line), build the copy, and run `tool new/check/promote` end to end.
# Never touches the real sibling checkout.
set -u
HERE=$(cd "$(dirname "$0")/.." && pwd)
SRC_HARNESS=${HARNESS_DIR:-$HERE/../rattle-harness}
T=$(mktemp -d /tmp/rh-integ.XXXXXX); trap "rm -rf \"$T\"" EXIT
P=0; F=0
ok() { P=$((P+1)); echo "ok   $1"; }
bad() { F=$((F+1)); echo "FAIL $1"; }

if [ ! -f "$SRC_HARNESS/src/main.rs" ]; then echo "no harness at $SRC_HARNESS"; exit 2; fi
C="$T/rattle-harness"
cp -a "$SRC_HARNESS" "$C" || { echo "copy failed"; exit 2; }
rm -rf "$C/build-tmp" "$C"/*.slice* "$C"/tmp "$C"/probe
cp "$HERE/integration/tool_cmd.rs" "$C/src/tool_cmd.rs"
python3 - "$C/src/main.rs" <<'PY'
import sys
p = sys.argv[1]
s = open(p).read()
if 'mod tool_cmd;' not in s:
    assert 'mod json;' in s, "anchor mod json; not found"
    s = s.replace('mod json;', 'mod json;\nmod tool_cmd;', 1)
old = '''    if args.len() >= 2 && args[1] == "skill" {
        std::process::exit(run_skill_cmd(&args[2..]));
    }'''
if 'tool_cmd::run_tool_cmd' not in s:
    assert old in s, "anchor skill dispatch not found"
    s = s.replace(old, old + '''
    if args.len() >= 2 && args[1] == "tool" {
        std::process::exit(tool_cmd::run_tool_cmd(&args[2..]));
    }''', 1)
open(p, 'w').write(s)
PY
diff -u "$SRC_HARNESS/src/main.rs" "$C/src/main.rs" > "$T/main.diff"
if grep -q '^+mod tool_cmd;$' "$T/main.diff" || grep -q '^+    if args.len() >= 2 && args\[1\] == "tool" {$' "$T/main.diff"; then
  # Older harness: the test injects mod + dispatch and the diff must be exactly 5 added lines.
  grep -q '^+mod tool_cmd;$' "$T/main.diff" && grep -q '^+        std::process::exit(tool_cmd::run_tool_cmd(&args\[2..\]));$' "$T/main.diff" && ok "main.rs diff is exactly: mod tool_cmd; + tool dispatch" || { bad "main.rs diff shape"; cat "$T/main.diff"; }
  [ "$(grep -c '^+' "$T/main.diff")" = "5" ] && ok "main.rs adds 5 lines (mod + 3-line dispatch + brace)" || { bad "main.rs adds 5 lines"; grep '^+' "$T/main.diff"; }
else
  # Current harness already carries mod tool_cmd + the dispatch: the test must change nothing.
  [ ! -s "$T/main.diff" ] && ok "main.rs already wires tool_cmd (diff empty)" || { bad "main.rs already wires tool_cmd but diff is non-empty"; cat "$T/main.diff"; }
  grep -q '^mod tool_cmd;$' "$SRC_HARNESS/src/main.rs" && grep -q 'tool_cmd::run_tool_cmd' "$SRC_HARNESS/src/main.rs" && ok "harness main.rs has mod tool_cmd + dispatch" || bad "harness main.rs wiring"
fi

( cd "$C" && ./build.sh ) > "$T/build.log" 2>&1
if [ $? = 0 ] && [ -x "$C/rattle_harness" ]; then ok "harness copy builds with tool_cmd (log: $(tail -1 "$T/build.log" | cut -c1-60))"; else bad "harness copy builds with tool_cmd"; tail -15 "$T/build.log"; echo "integration: $P passed, $F failed"; exit 1; fi
RH="$C/rattle_harness"

# regression: original harness tests still pass on the copy
if [ -x "$C/tests/bash-tool.sh" ]; then
  timeout 60 bash "$C/tests/bash-tool.sh" "$RH" > "$T/bash-tool.out" 2>&1 && grep -q 'failures=0' "$T/bash-tool.out" && ok "copy: bash-tool.sh failures=0" || { bad "copy: bash-tool.sh"; tail -3 "$T/bash-tool.out"; }
fi
if [ -x "$C/tests/parity-skill.sh" ]; then
  sed "s#^RT=.*#RT=$RH#" "$C/tests/parity-skill.sh" > "$C/tests/parity-skill.tmp"; timeout 60 bash "$C/tests/parity-skill.tmp" > "$T/parity-skill.out" 2>&1 && grep -q 'skill new refuses to overwrite' "$T/parity-skill.out" && ok "copy: parity-skill.sh still passes" || { bad "copy: parity-skill.sh"; tail -4 "$T/parity-skill.out"; }
fi

# end-to-end tool flow through the harness binary (Rattle-native)
W="$T/ws"; mkdir -p "$W"; cd "$W"
out=$("$RH" tool 2>&1); rc=$?
[ "$rc" = 2 ] && grep -q '^usage: rattle_harness tool new NAME' <<<"$out" && ok "tool with no subcommand prints usage, rc 2" || bad "tool with no subcommand prints usage, rc 2"
"$RH" tool new greet --description "greets names" --usage "greet alice bob" > "$T/new.out" 2>&1; rc=$?
[ "$rc" = 0 ] && [ -f "$W/.tools/greet.rattle" ] && [ -f "$W/.tools/greet_test.rt" ] && [ -f "$W/.tools/greet.meta" ] && [ -x "$W/.tools/greet" ] && [ -x "$W/.tools/greet.bin" ] && [ ! -e "$W/.tools/greet.lua" ] && ok "rattle_harness tool new scaffolds Rattle source + native binary in .tools/" || { bad "rattle_harness tool new scaffolds"; cat "$T/new.out"; }
"$RH" tool new greet --description x >/dev/null 2>&1; [ $? = 2 ] && ok "tool new refuses overwrite (rc 2)" || bad "tool new refuses overwrite (rc 2)"

# the new tool runs through the harness bash tool because <cwd>/.tools is on PATH
out=$("$RH" bash --cwd "$W" -- "greet via harness path")
grep -q '^via harness path$' <<<"$out" && grep -q 'exit_code=0 ' <<<"$out" && ok "harness bash runs new tool via PATH (greet -> 'via harness path')" || { bad "harness bash runs new tool via PATH"; echo "$out" | head -4; }

"$RH" tool check .tools/greet.rattle > "$T/check.out" 2>&1; rc=$?
[ "$rc" = 0 ] && grep -q '^7 passed, 0 failed$' "$T/check.out" && grep -q '^PASS compiles with rattle' "$T/check.out" && grep -q '^ok greet tests$' "$T/check.out" && ok "rattle_harness tool check passes (7 passed, 0 failed)" || { bad "rattle_harness tool check passes"; cat "$T/check.out"; }
"$RH" tool check .tools > "$T/checkd.out" 2>&1; [ $? = 0 ] && grep -q '^== .*greet.rattle$' "$T/checkd.out" && ok "rattle_harness tool check DIR walks .tools" || bad "rattle_harness tool check DIR walks .tools"
"$RH" tool new argtool --description "args tool" --usage "argtool in" --arg "input path yes Input file" --arg "n int no Count" > "$T/argnew.out" 2>&1; rc=$?
[ "$rc" = 0 ] && grep -qx 'arg=input path yes Input file' "$W/.tools/argtool.meta" && "$W/.tools/argtool.bin" --help | grep -q 'input  path  required  Input file' && ok "rattle_harness tool new --arg writes meta + native --help" || { bad "rattle_harness tool new --arg"; cat "$T/argnew.out"; }
"$RH" tool new argbad --arg "x badtype yes h" >/dev/null 2>&1; [ $? = 2 ] && [ ! -e "$W/.tools/argbad.rattle" ] && ok "rattle_harness tool new rejects bad arg schema rc 2" || bad "rattle_harness tool new rejects bad arg schema"
"$RH" tool check .tools/argtool.rattle > "$T/argchk.out" 2>&1; rc=$?
[ "$rc" = 0 ] && grep -q 'PASS metadata has description and usage (2 args)' "$T/argchk.out" && ok "rattle_harness tool check validates arg schema" || { bad "rattle_harness tool check arg schema"; cat "$T/argchk.out"; }
# a .rattle that does not compile fails check rc 1
"$RH" tool new brokentool --description "broken" >/dev/null 2>&1; echo 'not rattle at all' >> "$W/.tools/brokentool.rattle"
"$RH" tool check .tools/brokentool.rattle > "$T/bad.out" 2>&1; rc=$?
[ "$rc" = 1 ] && grep -q '^FAIL compiles with rattle' "$T/bad.out" && ok "rattle_harness tool check fails a tool that does not compile (rc 1)" || bad "rattle_harness tool check fails a bad tool"
rm -f "$W/.tools/brokentool."* "$W/.tools/brokentool"

out=$(LC_TOOLS_SHARED="$W/shared" "$RH" tool promote greet 2>&1); rc=$?
[ "$rc" = 0 ] && grep -q "^PROMOTED greet.rattle -> $W/shared$" <<<"$out" && [ -f "$W/shared/greet.rattle" ] && [ -f "$W/shared/greet_test.rt" ] && [ -x "$W/shared/greet.bin" ] && grep -q '^greet.rattle | greets names | greet alice bob | 0.1.0 | text:string\*' "$W/shared/INDEX.md" && ok "rattle_harness tool promote installs source+bin + indexes" || { bad "rattle_harness tool promote installs + indexes"; echo "$out"; cat "$W/shared/INDEX.md" 2>&1; }
LC_TOOLS_SHARED="$W/shared" "$RH" tool promote greet --description "greets, v2" --usage "greet x y" >/dev/null 2>&1 && [ "$(grep -c '^greet.rattle |' "$W/shared/INDEX.md")" = "1" ] && ls "$W/shared"/greet.rattle.bak-* >/dev/null 2>&1 && ok "rattle_harness tool promote re-promote keeps one INDEX line + .bak" || bad "rattle_harness tool promote re-promote"
LC_TOOLS_SHARED="$W/shared" "$RH" tool promote nope --description x --usage y >/dev/null 2>&1; [ $? = 2 ] && ok "rattle_harness tool promote refuses missing tool (rc 2)" || bad "rattle_harness tool promote refuses missing tool (rc 2)"
LC_TOOLS_SHARED="$W/shared" "$RH" tool promote greet --bin-dir "$W/bin" >/dev/null 2>&1 && PATH="$W/bin:$PATH" greet promoted via bin-dir > "$T/prombin.out" 2>&1 && [ "$(cat "$T/prombin.out")" = "promoted via bin-dir" ] && ok "promote --bin-dir symlink runs the promoted native tool on PATH" || bad "promote --bin-dir runs the promoted tool on PATH"
# direct call: no PATH, no shell, resolves shared binary
out=$(cd / && env -i HOME="$T/home" PATH=/nonexistent LC_TOOLS_SHARED="$W/shared" "$RH" tool call greet "direct call"); rc=$?
[ "$rc" = 0 ] && [ "$out" = "direct call" ] && ok "rattle_harness tool call runs the promoted binary with empty PATH" || bad "tool call empty PATH rc=$rc out=$out"

# QA fixes through the harness binary: hyphenated name e2e, quoted usage, promote atomicity
"$RH" tool new my-tool --description "dashed" --usage "my-tool a b" > "$T/hy.out" 2>&1; rc=$?
[ "$rc" = 0 ] && [ -f "$W/.tools/my-tool.rattle" ] && [ -x "$W/.tools/my-tool.bin" ] && ok "rattle_harness tool new my-tool writes files" || { bad "rattle_harness tool new my-tool"; cat "$T/hy.out"; }
out=$("$RH" bash --cwd "$W" -- "my-tool via harness dashed" 2>&1)
grep -q '^via harness dashed$' <<<"$out" && grep -q 'exit_code=0 ' <<<"$out" && ok "hyphen: rattle_harness bash runs my-tool via .tools PATH (stdout 'via harness dashed')" || { bad "hyphen: rattle_harness bash my-tool"; echo "$out" | head -4; }
out=$(cd "$W" && PATH="$W/.tools:$PATH" my-tool hi 2>&1); [ "$out" = "hi" ] && ok "hyphen: launcher on PATH prints hi" || bad "hyphen: launcher printed '$out'"
"$RH" tool check .tools/my-tool.rattle > "$T/hy-chk.out" 2>&1; rc=$?
[ "$rc" = 0 ] && grep -q '7 passed, 0 failed' "$T/hy-chk.out" && grep -q '^ok my-tool tests$' "$T/hy-chk.out" && ok "hyphen: rattle_harness tool check my-tool passes" || { bad "hyphen: tool check my-tool"; cat "$T/hy-chk.out"; }
"$RH" tool new quoted --usage 'say "hi" \ path' > "$T/q.out" 2>&1; rc=$?
out=$("$W/.tools/quoted.bin" OK 2>&1); [ "$rc" = 0 ] && [ "$out" = "OK" ] && ok "quoted --usage generates valid Rattle, runs" || { bad "quoted --usage"; cat "$T/q.out"; echo "$out"; }
out=$("$W/.tools/quoted.bin" 2>&1); rc=$?
[ "$rc" = 2 ] && grep -qF 'usage: say "hi" \ path' <<<"$out" && ok "quoted --usage: error message prints exact text" || bad "quoted --usage error text"
LC_TOOLS_SHARED="$W/shared2" "$RH" tool promote my-tool >/dev/null 2>&1 && grep -qx 'my-tool.rattle | dashed | my-tool a b | 0.1.0 | text:string\*' "$W/shared2/INDEX.md" && ok "promote hyphenated my-tool indexes my-tool.rattle" || bad "promote hyphenated my-tool"
printf '# sentinel\n' > "$W/shared2/INDEX.md"; chmod 444 "$W/shared2/INDEX.md"
"$RH" tool new ro-tool --description "ro" --usage "ro x" >/dev/null 2>&1
LC_TOOLS_SHARED="$W/shared2" "$RH" tool promote ro-tool > "$T/ro.out" 2>&1; rc=$?
chmod 644 "$W/shared2/INDEX.md"
[ "$rc" = 2 ] && [ ! -e "$W/shared2/ro-tool.bin" ] && [ "$(cat "$W/shared2/INDEX.md")" = "# sentinel" ] && ok "rattle_harness promote: read-only INDEX.md -> rc 2, no partial files" || { bad "rattle_harness promote read-only INDEX (rc=$rc)"; cat "$T/ro.out"; }
"$RH" tool check .tools/greet.rattle junk >/dev/null 2>&1; [ $? = 2 ] && ok "rattle_harness tool check extra arg rc 2" || bad "rattle_harness tool check extra arg"

# skill new/check still work in the same binary
mkdir -p "$T/sk"; ( cd "$T/sk" && "$RH" skill new demo-skill --description "Summarize a pull request for a busy reviewer" > "$T/sk.out" 2>&1 )
grep -q '^10 passed, 0 failed$' "$T/sk.out" && ok "skill new still works in integrated binary (10 passed, 0 failed)" || bad "skill new still works in integrated binary"
"$RH" skill check "$C/skills/skillsmith" >/dev/null 2>&1 && ok "skill check still works in integrated binary" || bad "skill check still works in integrated binary"

# help still prints
"$RH" --help | grep -q 'skill check DIR' && ok "--help unchanged (still lists skill subcommand)" || bad "--help unchanged"

echo "integration: $P passed, $F failed"
[ "$F" = "0" ]
