#!/bin/bash
# Rattle-native toolsmith tests: tool new / check / promote / call / index / search.
# Proof of the goal: tool new → NAME.rattle compiles with rattle, runs natively with
# empty PATH and no luajit reachable; promote installs source+meta+native binary;
# tool call validates then execs the binary directly; legacy .lua is never used.
set -u
HERE=$(cd "$(dirname "$0")/.." && pwd)
B=${BIN:-$HERE/rattle_toolsmith}
T=$(mktemp -d /tmp/ts-tool.XXXXXX); trap "rm -rf \"$T\"" EXIT
P=0; F=0
ok() { P=$((P+1)); echo "ok   $1"; }
bad() { F=$((F+1)); echo "FAIL $1"; }
W="$T/ws"; mkdir -p "$W"; cd "$W"
NOBIN="env -i HOME=$T/home PATH=/nonexistent"

# ── tool new ────────────────────────────────────────────────────────────────
out=$($B tool new greet --description "greets names" --usage "greet alice bob" 2>&1); rc=$?
[ "$rc" = 0 ] && [ -f "$W/.tools/greet.rattle" ] && [ -f "$W/.tools/greet_test.rt" ] && [ -f "$W/.tools/greet.meta" ] && [ -x "$W/.tools/greet.bin" ] && [ -x "$W/.tools/greet" ] && ok "tool new writes .rattle + _test.rt + .meta + native .bin + launcher" || { bad "tool new files rc=$rc"; echo "$out"; }
[ ! -e "$W/.tools/greet.lua" ] && [ ! -e "$W/.tools/greet_test.lua" ] && ok "tool new writes NO .lua files" || bad "tool new wrote lua"
grep -q '#!\[dialect(Rust)\]' "$W/.tools/greet.rattle" && grep -q 'pub fn run(' "$W/.tools/greet.rattle" && ok ".rattle source is Rattle Rust-dialect with run()" || bad ".rattle source shape"
file "$W/.tools/greet.bin" | grep -q 'ELF 64-bit' && ok "greet.bin is a native ELF executable" || bad "greet.bin not ELF"
echo "$out" | grep -qE 'Built .* \(native Rattle, [0-9]+ ms\)' && ok "tool new reports compile latency" || bad "no compile latency in output"
echo "$out" | grep -q 'Wrote .*\.rattle' && ok "tool new lists written source" || bad "tool new output"

# runs natively with empty PATH (no shell, no luajit, no PATH at all)
out=$(cd "$W" && $NOBIN "$B" tool call greet "hello world"); rc=$?
[ "$rc" = 0 ] && [ "$out" = "hello world" ] && ok "tool call greet runs native binary with empty PATH" || { bad "empty PATH call rc=$rc out=$out"; }
# launcher on PATH resolves the binary with a minimal PATH (sh + dirname)
out=$(cd "$W" && env -i HOME="$T/home" PATH="$W/.tools:/usr/bin:/bin" greet "via launcher"); rc=$?
[ "$rc" = 0 ] && [ "$out" = "via launcher" ] && ok "launcher NAME runs the native binary from .tools" || { bad "launcher rc=$rc out=$out"; }
# no luajit dependency: a fake luajit earlier on PATH must not be invoked
mkdir -p "$T/fakebin"; printf '#!/bin/sh\necho LUAJIT-CALLED >> %s/luajit.hit\nexit 99\n' "$T" > "$T/fakebin/luajit"; chmod +x "$T/fakebin/luajit"
out=$(cd "$W" && env -i HOME="$T/home" PATH="$T/fakebin:/usr/bin:/bin" "$B" tool call greet "no lua"); rc=$?
[ "$rc" = 0 ] && [ "$out" = "no lua" ] && [ ! -e "$T/luajit.hit" ] && ok "tool call never invokes luajit even when one is on PATH" || bad "luajit was invoked or call failed rc=$rc"

# duplicate refusal, bad name, bad arg
$B tool new greet --description dup >/dev/null 2>&1; [ $? = 2 ] && ok "tool new refuses overwrite rc 2" || bad "overwrite refusal"
$B tool new Bad_Name --description x >/dev/null 2>&1; [ $? = 2 ] && ok "tool new rejects bad name" || bad "bad name"
$B tool new piped --description "a|b" >/dev/null 2>&1; [ $? = 2 ] && ok "tool new rejects '|' in description" || bad "pipe desc"
$B tool new b --description d --arg "x weird yes h" >/dev/null 2>&1; [ $? = 2 ] && ok "tool new rejects bad arg type" || bad "bad arg type"
$B tool new b --description d --arg "x int no h" --arg "y int yes k" >/dev/null 2>&1; [ $? = 2 ] && ok "tool new rejects required after optional" || bad "arg order"
[ ! -e "$W/.tools/b.rattle" ] && ok "failed tool new writes nothing" || bad "failed tool new wrote files"

# custom --body-file: a real Rattle body with different logic
cat > "$T/twice_body.rt" <<'RT'
pub fn run(args: &Vec<String>) -> Option<String> {
    if args.is_empty() { return None; }
    let mut out = String::new();
    let mut i: usize = 0;
    while i < args.len() {
        out.push_str(&args[i]); out.push_str(&args[i]);
        i += 1;
    }
    Some(out)
}
RT
$B tool new twice --description "doubles text" --usage "twice TEXT" --arg "text string yes Text to double" --body-file "$T/twice_body.rt" >/dev/null 2>&1; rc=$?
out=$(cd "$W" && $NOBIN "$B" tool call twice abc 2>&1); rc2=$?
[ "$rc" = 0 ] && [ "$rc2" = 0 ] && [ "$out" = "abcabc" ] && ok "tool new --body-file injects real logic (twice abc -> abcabc)" || bad "body-file rc=$rc/$rc2 out=$out"

# ── tool check ──────────────────────────────────────────────────────────────
$B tool check "$W/.tools/greet.rattle" > "$T/chk.out" 2>&1; rc=$?
[ "$rc" = 0 ] && grep -q '7 passed, 0 failed' "$T/chk.out" && grep -q '^PASS compiles with rattle' "$T/chk.out" && grep -q '^PASS tests pass' "$T/chk.out" && grep -q '^ok greet tests$' "$T/chk.out" && ok "tool check: compiles with rattle + native test + metadata (7 passed)" || { bad "tool check rc=$rc"; cat "$T/chk.out"; }
grep -q 'PASS metadata has description and usage' "$T/chk.out" && ok "tool check validates metadata + arg schema" || bad "check metadata"
grep -qi 'hlcheck' "$T/chk.out" && bad "tool check still mentions hlcheck" || ok "tool check never mentions hlcheck"
$B tool check "$W/.tools" > "$T/chkd.out" 2>&1; rc=$?
[ "$rc" = 0 ] && grep -q '^== .*greet\.rattle' "$T/chkd.out" && grep -q '^== .*twice\.rattle' "$T/chkd.out" && ok "tool check DIR walks every *.rattle tool" || { bad "check DIR rc=$rc"; cat "$T/chkd.out"; }

# failing test -> rc 1
$B tool new badt --description "bad test" >/dev/null 2>&1
cp "$W/.tools/badt.rattle" "$T/badt.bak"; sed -i 's/Some(text) => { writeln/Some(text) => { let _ = text.len(); writeln/' "$W/.tools/badt.rattle"
# make the test fail: change tool's run to return None always
python3 - "$W/.tools/badt.rattle" <<'PY'
import sys
p=sys.argv[1]; s=open(p).read()
s=s.replace('pub fn run(args: &Vec<String>) -> Option<String> {\n    if args.is_empty() { return None; }','pub fn run(args: &Vec<String>) -> Option<String> {\n    if args.len() >= 0 { return None; }')
open(p,'w').write(s)
PY
$B tool check "$W/.tools/badt.rattle" > "$T/badt.out" 2>&1; rc=$?
[ "$rc" = 1 ] && grep -q 'FAIL tests pass' "$T/badt.out" && ok "tool check fails when the native test fails (rc 1)" || { bad "failing test rc=$rc"; tail -6 "$T/badt.out"; }

# compile error -> rc 1
$B tool new badc --description "bad compile" >/dev/null 2>&1; echo 'this is not rattle' >> "$W/.tools/badc.rattle"
$B tool check "$W/.tools/badc.rattle" > "$T/badc.out" 2>&1; rc=$?
[ "$rc" = 1 ] && grep -q 'FAIL compiles with rattle' "$T/badc.out" && ok "tool check fails on a Rattle compile error (rc 1)" || { bad "compile error rc=$rc"; tail -6 "$T/badc.out"; }

# missing meta -> fail
$B tool new nometa --description "no meta" >/dev/null 2>&1; rm -f "$W/.tools/nometa.meta"
$B tool check "$W/.tools/nometa.rattle" > "$T/nm.out" 2>&1; rc=$?
[ "$rc" = 1 ] && grep -q 'FAIL metadata has description and usage' "$T/nm.out" && ok "tool check flags missing .meta" || bad "no meta rc=$rc"

# malformed schema -> fail; malformed version -> fail
$B tool new badmeta --description "bad meta" >/dev/null 2>&1
printf 'name=badmeta\ndescription=d\nusage=u\nversion=0.1.0\narg=x weird yes X\n' > "$W/.tools/badmeta.meta"
$B tool check "$W/.tools/badmeta.rattle" > "$T/bm.out" 2>&1; rc=$?
[ "$rc" = 1 ] && grep -q 'FAIL metadata args schema' "$T/bm.out" && ok "tool check flags malformed arg schema" || bad "bad schema rc=$rc"
printf 'name=badmeta\ndescription=d\nusage=u\nversion=abc\narg=x int yes X\n' > "$W/.tools/badmeta.meta"
$B tool check "$W/.tools/badmeta.rattle" > "$T/bv.out" 2>&1; rc=$?
[ "$rc" = 1 ] && grep -q 'FAIL metadata version: abc' "$T/bv.out" && ok "tool check flags malformed version" || bad "bad version rc=$rc"

# a .lua file is refused by check (Rattle source only)
printf '#!/usr/bin/env luajit\nprint(1)\n' > "$W/.tools/legacy.lua"
printf 'name=legacy\ndescription=d\nusage=u\n' > "$W/.tools/legacy.meta"
$B tool check "$W/.tools/legacy.lua" > "$T/lg.out" 2>&1; rc=$?
[ "$rc" = 1 ] && grep -q 'FAIL Rattle source' "$T/lg.out" && ok "tool check refuses a .lua file" || bad "lua check rc=$rc"

# no args / not found
$B tool check >/dev/null 2>&1; [ $? = 2 ] && ok "tool check no arg rc 2" || bad "check no arg"
$B tool check "$T/does-not-exist.rattle" >/dev/null 2>&1; [ $? = 2 ] && ok "tool check missing path rc 2" || bad "check missing"

# check never touches .tools with stray files
[ ! -e "$W/.tools/.rts" ] && ok "tool check leaves no staging files in .tools" || bad "staging litter"

# ── tool promote ────────────────────────────────────────────────────────────
export LC_TOOLS_SHARED="$T/shared"
out=$($B tool promote greet 2>&1); rc=$?
[ "$rc" = 0 ] && echo "$out" | grep -q "^PROMOTED greet.rattle -> $T/shared$" && [ -f "$T/shared/greet.rattle" ] && [ -f "$T/shared/greet_test.rt" ] && [ -x "$T/shared/greet.bin" ] && [ -f "$T/shared/greet.meta" ] && ok "tool promote installs source + test + meta + native binary" || { bad "promote rc=$rc"; echo "$out"; }
echo "$out" | grep -qE 'built greet in [0-9]+ ms, tests passed' && ok "promote builds and runs the native test, reporting compile ms" || bad "promote latency line"
head -1 "$T/shared/INDEX.md" | grep -q '^# Shared Rattle tools' && ok "promote generates INDEX.md header (Rattle)" || { bad "index header"; head -1 "$T/shared/INDEX.md"; }
grep -Fqx 'greet.rattle | greets names | greet alice bob | 0.1.0 | text:string*' "$T/shared/INDEX.md" && grep -qE '^- [0-9]{8}-[0-9]{6} \| greet\.rattle \| 0\.1\.0 \| promoted: greets names$' "$T/shared/INDEX.md" && ok "promote writes INDEX row + changelog entry" || { bad "index row"; cat "$T/shared/INDEX.md"; }
grep -qx 'version=0.1.0' "$T/shared/greet.meta" && ok "shared meta has version=0.1.0" || bad "meta version"
out=$($B tool promote greet --description "greets, v2" --usage "greet x" 2>&1); rc=$?
[ "$rc" = 0 ] && grep -Fqx 'greet.rattle | greets, v2 | greet x | 0.1.1 | text:string*' "$T/shared/INDEX.md" && grep -qx 'version=0.1.1' "$T/shared/greet.meta" && grep -qx 'version=0.1.0' "$W/.tools/greet.meta" && ok "re-promote bumps 0.1.0 -> 0.1.1, rewrites shared meta, source untouched" || { bad "re-promote"; cat "$T/shared/INDEX.md"; }
[ "$(grep -c '^- [0-9]\{8\}-[0-9]\{6\} | greet\.rattle | ' "$T/shared/INDEX.md")" = "2" ] && ok "changelog is append-only (2 entries)" || bad "changelog count"
ls "$T/shared"/greet.rattle.bak-* >/dev/null 2>&1 && ls "$T/shared"/greet.bin.bak-* >/dev/null 2>&1 && ls "$T/shared"/greet.meta.bak-* >/dev/null 2>&1 && ls "$T/shared"/INDEX.md.bak-* >/dev/null 2>&1 && ok "re-promote keeps .bak-<time> copies (source, bin, meta, index)" || bad "bak copies"

# refusal codes
$B tool promote no-such-tool >/dev/null 2>&1; [ $? = 2 ] && ok "promote missing tool rc 2" || bad "promote missing"
$B tool new notest --description d >/dev/null 2>&1; rm -f "$W/.tools/notest_test.rt"
out=$($B tool promote notest 2>&1); rc=$?; [ "$rc" = 3 ] && echo "$out" | grep -q 'REFUSED: missing .*_test.rt' && ok "promote missing test rc 3" || { bad "promote notest rc=$rc"; echo "$out"; }
out=$($B tool promote badc 2>&1); rc=$?; [ "$rc" = 5 ] && echo "$out" | grep -q 'REFUSED: rattle compile did not pass' && [ ! -e "$T/shared/badc.bin" ] && ok "promote compile failure rc 5, nothing copied" || { bad "promote badc rc=$rc"; echo "$out"; }
out=$($B tool promote badt 2>&1); rc=$?; [ "$rc" = 6 ] && echo "$out" | grep -q 'REFUSED: .*_test.rt failed' && [ ! -e "$T/shared/badt.bin" ] && ok "promote test failure rc 6, nothing copied" || { bad "promote badt rc=$rc"; echo "$out"; }
out=$($B tool promote "$W/.tools/badmeta.rattle" 2>&1); rc=$?; [ "$rc" = 2 ] && echo "$out" | grep -q 'REFUSED: bad version' && ok "promote refuses malformed version rc 2" || { bad "promote badver rc=$rc"; echo "$out"; }
printf 'name=legacy2\ndescription=d\nusage=u\n' > "$W/.tools/legacy2.meta"; cp "$W/.tools/legacy.lua" "$W/.tools/legacy2.lua"; cp "$W/.tools/greet_test.rt" "$W/.tools/legacy2_test.rt"
out=$($B tool promote legacy2 2>&1); rc=$?; [ "$rc" = 2 ] && echo "$out" | grep -q 'legacy Lua tool' && ok "promote refuses a legacy .lua tool, nothing copied" || { bad "promote lua rc=$rc"; echo "$out"; }
# a .rattle that still calls luajit is refused
$B tool new sneaky --description d >/dev/null 2>&1; printf '// luajit should not be called\n' >> "$W/.tools/sneaky.rattle"
out=$($B tool promote sneaky 2>&1); rc=$?; [ "$rc" = 5 ] && echo "$out" | grep -q 'REFUSED: sneaky.rattle or its test calls Lua/luajit' && ok "promote refuses a tool source that calls luajit" || { bad "promote sneaky rc=$rc"; echo "$out"; }

# promote --bin-dir: symlink to native binary
$B tool promote twice --bin-dir "$T/linked" >/dev/null 2>&1; rc=$?
[ "$rc" = 0 ] && [ -L "$T/linked/twice" ] && [ "$(readlink "$T/linked/twice")" = "$T/shared/twice.bin" ] && out=$("$T/linked/twice" xy 2>&1) && [ "$out" = "xyxy" ] && ok "promote --bin-dir symlinks the native binary and it runs" || { bad "bin-dir rc=$rc"; ls -la "$T/linked" 2>&1; }
# read-only INDEX -> rc 2, no partial copies
chmod 444 "$T/shared/INDEX.md"
out=$($B tool promote twice --description "newer" 2>&1); rc=$?
chmod 644 "$T/shared/INDEX.md"
[ "$rc" = 2 ] && echo "$out" | grep -q 'not writable' && ok "promote with read-only INDEX.md refuses rc 2" || { bad "ro index rc=$rc"; echo "$out"; }

# ── tool call on a promoted shared-dir tool (empty cwd, no PATH) ────────────
out=$(cd "$T" && $NOBIN LC_TOOLS_SHARED="$T/shared" "$B" tool call greet "from shared"); rc=$?
[ "$rc" = 0 ] && [ "$out" = "from shared" ] && ok "tool call resolves promoted NAME.bin from LC_TOOLS_SHARED with empty PATH" || bad "promoted call rc=$rc out=$out"

# ── tool call validation / json / timeout / errors ──────────────────────────
$B tool new nums --description "numbers" --usage "nums count [flag]" --arg "count int yes How many" --arg "flag bool no Flag" >/dev/null 2>&1
out=$(cd "$W" && $NOBIN "$B" tool call --json nums 5 true); rc=$?
echo "$out" | grep -q '"exit_code":0' && echo "$out" | grep -q '"ok":true' && echo "$out" | grep -q '"stdout":"5 true\\n"' && ok "tool call --json reports exit_code/ok/stdout" || { bad "json form rc=$rc"; echo "$out"; }
out=$(cd "$W" && $NOBIN "$B" tool call --json nums notanint 2>/dev/null); rc=$?
[ "$rc" = 2 ] && echo "$out" | grep -q '"path":null' && echo "$out" | grep -q "expected int" && ok "tool call --json bad arg -> rc 2, path null, nothing ran" || { bad "json bad arg rc=$rc"; echo "$out"; }
out=$(cd "$W" && $NOBIN "$B" tool call nums 2>&1); rc=$?
[ "$rc" = 2 ] && echo "$out" | grep -q "missing required argument 'count'" && ok "tool call missing required -> rc 2" || bad "missing required rc=$rc out=$out"
out=$(cd "$W" && $NOBIN "$B" tool call nums 5 true extra 2>&1); rc=$?
[ "$rc" = 2 ] && echo "$out" | grep -q 'unexpected argument' && ok "tool call extra arg -> rc 2" || bad "extra arg rc=$rc"
out=$(cd "$W" && $NOBIN "$B" tool call nums 5 maybe 2>&1); rc=$?
[ "$rc" = 2 ] && echo "$out" | grep -q 'expected bool' && ok "tool call mistyped bool -> rc 2" || bad "bool rc=$rc"
# metacharacters are not shell-expanded
out=$(cd "$W" && $NOBIN "$B" tool call greet '; touch /tmp/TS_PWNED'); rc=$?
[ ! -e /tmp/TS_PWNED ] && [ "$out" = "; touch /tmp/TS_PWNED" ] && ok "tool call: metacharacters reach the binary verbatim (no shell)" || bad "shell injection"
# --timeout: a tool that loops forever is killed and reported
cat > "$T/spin_body.rt" <<'RT'
pub fn run(args: &Vec<String>) -> Option<String> {
    let _ = args;
    loop { let mut x: u64 = 0; while x < 1000000000 { x = x + 1; } }
}
RT
$B tool new spin --description "spins forever" --usage "spin" --arg "x string no ignored" --body-file "$T/spin_body.rt" >/dev/null 2>&1
out=$(cd "$W" && $NOBIN "$B" tool call --json --timeout 1 spin 2>&1); rc=$?
[ "$rc" = 124 ] && echo "$out" | grep -q '"timed_out":true' && echo "$out" | grep -q 'TIMEOUT after 1s' && ok "tool call --timeout kills the native tool and reports rc 124" || { bad "timeout rc=$rc"; echo "$out"; }
# missing native tool: clear message, and a legacy .lua is NOT used as fallback
mkdir -p "$T/legacyws/.tools"; cp "$W/.tools/legacy.lua" "$T/legacyws/.tools/onlylua.lua"; printf 'name=onlylua\ndescription=d\nusage=u\n' > "$T/legacyws/.tools/onlylua.meta"
out=$(cd "$T/legacyws" && $NOBIN "$B" tool call onlylua x 2>&1); rc=$?
[ "$rc" = 2 ] && echo "$out" | grep -q "native tool 'onlylua' not found" && echo "$out" | grep -q 'legacy Lua tool' && ok "missing native tool fails clearly; legacy .lua NOT run as fallback" || { bad "legacy fallback rc=$rc out=$out"; }
out=$(cd "$T/legacyws" && $NOBIN "$B" tool call nope 2>&1); rc=$?
[ "$rc" = 2 ] && echo "$out" | grep -q "native tool 'nope' not found" && ok "unknown tool -> rc 2 clear message" || bad "unknown rc=$rc"
# options: duplicate, --dir form, unknown, name rules
$B tool call --json --json greet x >/dev/null 2>&1; [ $? = 2 ] && ok "duplicate --json rc 2" || bad "dup json"
$B tool call --dir >/dev/null 2>&1; [ $? = 2 ] && ok "--dir without value rc 2" || bad "dir no value"
$B tool call --dir --json greet >/dev/null 2>&1; [ $? = 2 ] && ok "--dir followed by flag rc 2" || bad "dir flag"
$B tool call ../greet >/dev/null 2>&1; [ $? = 2 ] && ok "path-like tool name rejected rc 2" || bad "path name"
$B tool call >/dev/null 2>&1; [ $? = 2 ] && ok "tool call missing NAME rc 2" || bad "missing name"
out=$(cd "$T" && $NOBIN "$B" tool call --dir "$W/.tools" greet "via dir"); rc=$?
[ "$rc" = 0 ] && [ "$out" = "via dir" ] && ok "tool call --dir looks in the given dir" || bad "--dir rc=$rc"

# ── index / search ──────────────────────────────────────────────────────────
# note: the ro-INDEX refusal above aborted a re-promote of `twice` after staging nothing, so the
# index on disk still reflects the last successful promote; regenerate once to confirm --check.
$B tool index > "$T/iw0.out" 2>&1; rc=$?
$B tool index --check > "$T/ic.out" 2>&1; rc=$?
[ "$rc" = 0 ] && grep -q '^INDEX.md up to date' "$T/ic.out" && ok "tool index --check passes after regenerate" || { bad "index check rc=$rc"; cat "$T/ic.out"; }
$B tool index > "$T/iw.out" 2>&1; rc=$?
[ "$rc" = 0 ] && grep -q '^WROTE .*INDEX.md' "$T/iw.out" && ok "tool index regenerates INDEX.md from *.meta" || bad "index regen rc=$rc"
out=$($B tool search greet 2>&1); rc=$?
[ "$rc" = 0 ] && echo "$out" | grep -q '^greet\.rattle |' && ok "tool search finds greet" || bad "search rc=$rc out=$out"
$B tool search zzzznomatch >/dev/null 2>&1; [ $? = 1 ] && ok "tool search no match rc 1" || bad "search nomatch"
$B tool search >/dev/null 2>&1; [ $? = 2 ] && ok "tool search no words rc 2" || bad "search no words"

# ── end-to-end through the harness bash tool: .tools on PATH, script calls greet ──
RH=${HARNESS_BIN:-$HERE/../rattle-harness/rattle_harness}
if [ -x "$RH" ]; then
  out=$("$RH" bash --cwd "$W" -- "greet via-harness-path" 2>&1)
  echo "$out" | grep -q '^via-harness-path$' && echo "$out" | grep -q 'exit_code=0 ' && ok "harness bash PATH finds launcher greet and prints via-harness-path" || { bad "harness e2e"; echo "$out" | head -5; }
fi

echo "tool: $P passed, $F failed"
[ "$F" = "0" ]
