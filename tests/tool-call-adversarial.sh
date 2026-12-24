#!/bin/bash
# Adversarial suite for `tool call` (rattle_harness / rattle_toolsmith), Rattle-native.
# Every rejection case must leave the sentinel file untouched: nothing ran.
# Usage: bash tests/tool-call-adversarial.sh [BIN]
set -u
HERE=$(cd "$(dirname "$0")/.." && pwd)
B=${1:-${BIN:-$HERE/rattle_toolsmith}}
[ -x "$B" ] || { echo "no executable binary at $B" >&2; exit 2; }
B=$(cd "$(dirname "$B")" && pwd)/$(basename "$B")
T=$(mktemp -d /tmp/rh-adv.XXXXXX); trap 'chmod -R u+rwX "$T" 2>/dev/null; rm -rf "$T"' EXIT
W="$T/ws"; mkdir -p "$W/.tools" "$T/home/lc-tools/shared"
cd "$W" || exit 2
P=0; F=0
ok()  { P=$((P+1)); echo "ok   $1"; }
bad() { F=$((F+1)); echo "FAIL $1"; }
NOBIN="env -i HOME=$T/home PATH=/nonexistent ADV_MARK=$T/mark"

# one real Rattle marker tool: writes ADV_MARK when it runs. Body reads the env var.
cat > "$T/mark_body.rt" <<'RT'
use std::env;
use std::fs;

pub fn run(args: &Vec<String>) -> Option<String> {
    let mut out = String::new();
    let mut i: usize = 0;
    while i < args.len() { if i > 0 { out.push(' '); } out.push_str(&args[i]); i += 1; }
    let mark = match env::var("ADV_MARK") { Ok(v) => v, Err(_) => String::new() };
    if !mark.is_empty() { let _ = fs::write(mark, b"ran\n"); }
    if args.len() >= 1 && args[0] == "exit7" { std::process::exit(7); }
    if args.len() >= 1 && args[0] == "exit1" { std::process::exit(1); }
    Some(out)
}
RT
"$B" tool new marked --description "marks when run" --usage "marked first [rest]" --arg "first string yes First arg" --arg "rest string no Second arg" --body-file "$T/mark_body.rt" >/dev/null 2>&1 || { echo "cannot create marked tool"; exit 2; }
rm -f "$T/mark"

# 1) a good call runs and marks
out=$(ADV_MARK="$T/mark" "$B" tool call marked hello 2>/dev/null); rc=$?
[ "$rc" = 0 ] && [ "$out" = "hello" ] && [ -f "$T/mark" ] && ok "good args run the tool (sentinel written, stdout=hello)" || bad "good call rc=$rc out=$out"
rm -f "$T/mark"

# 2) every schema rejection leaves the sentinel absent and returns rc 2
check_reject() { # name, then args to `tool call marked`
  local name=$1; shift
  rm -f "$T/mark"
  local out rc
  out=$(ADV_MARK="$T/mark" "$B" tool call marked "$@" 2>&1); rc=$?
  if [ "$rc" = 2 ] && [ ! -e "$T/mark" ]; then ok "reject $name (rc 2, nothing ran)"; else bad "reject $name rc=$rc sentinel=$([ -e "$T/mark" ] && echo YES || echo no)"; fi
}
check_reject "extra arg" a b c
check_reject "three args" a b c
# missing required: marked has optional second, so test a separate int-required tool
"$B" tool new nums --description "nums" --usage "nums count [flag]" --arg "count int yes Count" --arg "flag bool no Flag" >/dev/null 2>&1
checkrej2() {
  local name=$1; shift
  local out rc
  out=$(ADV_MARK="$T/mark" "$B" tool call nums "$@" 2>&1); rc=$?
  if [ "$rc" = 2 ] && [ ! -e "$T/mark" ]; then ok "reject $name (rc 2)"; else bad "reject $name rc=$rc"; fi
}
checkrej2 "no args" 
checkrej2 "int not int" abc
checkrej2 "float for int" 1.5
checkrej2 "bool not bool" 5 maybe
checkrej2 "int overflow-ish" 99999999999999999999
checkrej2 "extra after optional" 5 true extra
checkrej2 "empty int" ""
# note: nums has no sentinel body (default join) so these prove validation only via rc

# 3) --json rejections: path null, ok false, error text, rc 2, nothing ran
rm -f "$T/mark"
out=$(ADV_MARK="$T/mark" "$B" tool call --json marked 2>&1); rc=$?
echo "$out" | grep -q '"path":null' && echo "$out" | grep -q '"ok":false' && echo "$out" | grep -q '"exit_code":2' && echo "$out" | grep -q 'missing required argument' && [ "$rc" = 2 ] && [ ! -e "$T/mark" ] && ok "--json missing required: path null, ok false, rc 2, nothing ran" || bad "--json missing required rc=$rc out=$out"
out=$(ADV_MARK="$T/mark" "$B" tool call --json marked a b c 2>&1); rc=$?
echo "$out" | grep -q 'unexpected argument' && [ "$rc" = 2 ] && [ ! -e "$T/mark" ] && ok "--json extra arg rejected" || bad "--json extra rc=$rc"

# 4) --json good call + metacharacters round-trip; no shell
out=$(ADV_MARK="$T/mark" "$B" tool call --json marked 'a "b" ; $(touch /tmp/ADV_PWNED)' 2>/dev/null); rc=$?
[ ! -e /tmp/ADV_PWNED ] && echo "$out" | grep -q '\\"b\\"' && echo "$out" | grep -q 'ADV_PWNED' && echo "$out" | grep -q '"ok":true' && ok "--json round-trips quotes, metacharacters not shell-expanded" || bad "--json metachars rc=$rc out=$out"

# 5) exit codes pass through
ADV_MARK="$T/mark" "$B" tool call marked exit7 >/dev/null 2>&1; [ $? = 7 ] && ok "exit code 7 passed through" || bad "exit7"
ADV_MARK="$T/mark" "$B" tool call marked exit1 >/dev/null 2>&1; [ $? = 1 ] && ok "exit code 1 passed through" || bad "exit1"
out=$(ADV_MARK="$T/mark" "$B" tool call --json marked exit7 2>/dev/null); rc=$?
echo "$out" | grep -q '"exit_code":7' && echo "$out" | grep -q '"ok":false' && [ "$rc" = 7 ] && ok "--json exit_code 7, ok false" || bad "json exit7 rc=$rc"

# 6) option handling
for case in "--json --json marked a" "--dir" "--dir --json marked a" "--dir= marked a" "--timeout" "--timeout 0 marked a" "--timeout 99999 marked a" "--timeout abc marked a" "--unknown marked a" "-- marked"; do
  "$B" tool call $case >/dev/null 2>&1; rc=$?
  [ "$rc" = 2 ] && ok "option rejection: tool call $case" || bad "option case '$case' rc=$rc"
done
out=$("$B" tool call -- marked ok 2>&1); rc=$?
[ "$rc" = 0 ] && [ "$out" = "ok" ] && ok "-- NAME form works" || bad "-- NAME rc=$rc out=$out"
out=$("$B" tool call marked -- --weird 2>&1); rc=$?
[ "$rc" = 0 ] && [ "$out" = "--weird" ] && ok "NAME -- --arg keeps leading dashes verbatim" || bad "leading dashes rc=$rc out=$out"

# 7) name rules
for nm in "../marked" "a/b" "-x" "A" "marked.lua" ""; do
  "$B" tool call "$nm" >/dev/null 2>&1; rc=$?
  [ "$rc" = 2 ] && ok "invalid tool name rejected: '$nm'" || bad "name '$nm' rc=$rc"
done
"$B" tool call . >/dev/null 2>&1; [ $? = 2 ] && ok "name '.' rejected" || bad "name dot"

# 8) metadata fail-closed: existing but unreadable / directory / malformed schema / non-UTF8
cp "$W/.tools/marked.rattle" "$W/.tools/m1.rattle"; cp "$W/.tools/marked.bin" "$W/.tools/m1.bin"
printf 'name=m1\ndescription=d\nusage=u\narg=x weird yes X\n' > "$W/.tools/m1.meta"
out=$("$B" tool call m1 x 2>&1); rc=$?
[ "$rc" = 2 ] && echo "$out" | grep -q 'bad args schema' && ok "malformed meta schema -> rc 2, nothing runs" || bad "malformed meta rc=$rc"
rm -f "$W/.tools/m1.meta"; mkdir -p "$W/.tools/m1.meta"
out=$("$B" tool call m1 x 2>&1); rc=$?
[ "$rc" = 2 ] && echo "$out" | grep -q 'not a regular file' && ok "directory at NAME.meta -> rc 2" || bad "dir meta rc=$rc"
rmdir "$W/.tools/m1.meta"; printf 'name=m1\ndescription=d\nusage=u\narg=x string yes \xff\xfe\n' > "$W/.tools/m1.meta"
out=$("$B" tool call m1 x 2>&1); rc=$?
[ "$rc" = 2 ] && echo "$out" | grep -q 'not valid UTF-8' && ok "non-UTF-8 meta -> rc 2" || bad "non-utf8 meta rc=$rc"
printf 'name=m1\ndescription=d\nusage=u\narg=x string yes X\n' > "$W/.tools/m1.meta"; chmod 000 "$W/.tools/m1.meta"
# root can read 000 files; only assert when the process really cannot read it
if [ "$(id -u)" != "0" ]; then
  out=$("$B" tool call m1 x 2>&1); rc=$?
  [ "$rc" = 2 ] && echo "$out" | grep -q 'unreadable' && ok "unreadable meta -> rc 2" || bad "unreadable meta rc=$rc out=$out"
fi
chmod 644 "$W/.tools/m1.meta" 2>/dev/null; rm -f "$W/.tools/m1."*
# meta with no arg= lines passes through unvalidated
cp "$W/.tools/marked.rattle" "$W/.tools/m2.rattle"; cp "$W/.tools/marked.bin" "$W/.tools/m2.bin"
printf 'name=m2\ndescription=d\nusage=u\n' > "$W/.tools/m2.meta"
out=$("$B" tool call m2 one two three 2>&1); rc=$?
[ "$rc" = 0 ] && [ "$out" = "one two three" ] && ok "meta without arg= passes args through" || bad "no-schema rc=$rc out=$out"
# missing meta passes through too
rm -f "$W/.tools/m2.meta"
out=$("$B" tool call m2 one two 2>&1); rc=$?
[ "$rc" = 0 ] && [ "$out" = "one two" ] && ok "missing meta passes args through (no schema)" || bad "missing meta rc=$rc"

# 9) non-executable binary at NAME.bin -> rc 2 clear message
cp "$W/.tools/marked.bin" "$W/.tools/m3.bin"; chmod 644 "$W/.tools/m3.bin"
out=$("$B" tool call m3 x 2>&1); rc=$?
[ "$rc" = 2 ] && echo "$out" | grep -q 'is not executable' && ok "non-executable NAME.bin -> rc 2" || bad "nonexec rc=$rc out=$out"
rm -f "$W/.tools/m3.bin"

# 10) a tool dir named luajit / a fake luajit binary in .tools or PATH is never consulted
printf '#!/bin/sh\necho HIJACK >> %s/hijack\n' "$T" > "$W/.tools/luajit"; chmod +x "$W/.tools/luajit"
out=$(cd "$W" && env -i HOME="$T/home" PATH="$W/.tools:/usr/bin:/bin" "$B" tool call marked hello 2>&1); rc=$?
[ "$rc" = 0 ] && [ "$out" = "hello" ] && [ ! -e "$T/hijack" ] && ok "fake luajit in .tools on PATH is never run" || bad "luajit hijack rc=$rc"
rm -f "$W/.tools/luajit"

# 11) legacy NAME.lua alone is not a tool: clear message, no execution
printf '#!/bin/sh\necho LEGACY >> %s/legacy.ran\nexit 0\n' "$T" > "$W/.tools/oldtool.lua"; chmod +x "$W/.tools/oldtool.lua"
printf 'name=oldtool\ndescription=d\nusage=u\n' > "$W/.tools/oldtool.meta"
out=$("$B" tool call oldtool x 2>&1); rc=$?
[ "$rc" = 2 ] && [ ! -e "$T/legacy.ran" ] && echo "$out" | grep -q 'legacy Lua tool' && ok "legacy .lua is never executed or fallen back to" || bad "legacy rc=$rc out=$out"
[ -f "$W/.tools/oldtool.lua" ] && ok "legacy .lua file stays on disk (not deleted)" || bad "legacy file removed"

# 12) timeout: real spin tool killed, rc 124, timed_out true, no leftover process
"$B" tool new spin --description "spins" --usage "spin" --arg "x string no ignored" --body-file /dev/stdin >/dev/null 2>&1 <<'RT'
pub fn run(args: &Vec<String>) -> Option<String> {
    let _ = args;
    loop { let mut x: u64 = 0; while x < 1000000000 { x = x + 1; } }
}
RT
out=$(env -i HOME="$T/home" PATH=/nonexistent "$B" tool call --json --timeout 1 spin 2>&1); rc=$?
[ "$rc" = 124 ] && echo "$out" | grep -q '"timed_out":true' && echo "$out" | grep -q '"exit_code":124' && ok "spin tool killed by --timeout 1 -> rc 124 timed_out true" || { bad "timeout rc=$rc"; echo "$out" | head -2; }

echo "adversarial (Rattle-native): $P passed, $F failed"
[ "$F" = "0" ]
