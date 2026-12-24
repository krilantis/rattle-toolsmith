#!/bin/bash
# Proof of the skillsmith goal: a finished work record (Blood install + hello test,
# real commands and outputs from a Linux server on 2026-12-24) becomes a COMPLETE skill
# folder: SKILL.md (triggering description, When to Use, numbered procedure with
# real commands, pitfalls, verification, references) + references/*.md + a matched
# Rattle-native tool generated and promoted by the toolsmith. Validates and loads.
set -u
HERE=$(cd "$(dirname "$0")/.." && pwd)
B=${BIN:-$HERE/rattle_toolsmith}
T=$(mktemp -d /tmp/ts-fromwork.XXXXXX); trap "rm -rf \"$T\"" EXIT
P=0; F=0
ok() { P=$((P+1)); echo "ok   $1"; }
bad() { F=$((F+1)); echo "FAIL $1"; }
W="$T/ws"; mkdir -p "$W"; cd "$W"
export LC_TOOLS_SHARED="$T/shared"

# ── the real work record ────────────────────────────────────────────────────
cat > "$T/blood-install-record.md" <<'MD'
# Install and test the Blood compiler toolchain

when: You need the Blood language compiler (anomalyco/blood) installed on a Linux x86_64 server and want to confirm it actually builds and runs a project.
tags: [blood, toolchain, install, verify]

## Steps

```sh
$ /tmp/blood-install.sh --version 0.0.22
Installed blood 0.0.22 to /home/ubuntu/.blood/toolchains/v0.0.22
Set default toolchain to 0.0.22 (/home/ubuntu/.blood/bin/blood)
$ /home/ubuntu/.blood/bin/blood --version
blood 0.0.22 (#22a8a91f, store vintage #97d9c993)
$ ls -la /home/ubuntu/.blood/toolchains/v0.0.22
blood  blood-dev  std-store/
```

## Create and test the hello project

```sh
$ cd /home/ubuntu/trials/blood/hello && ~/.blood/bin/blood check
ok: check
$ ~/.blood/bin/blood test
ok listed=0 picked=1 executed=0 passed=1 failed=0 skipped=0 refused=0 cached=1
$ ~/.blood/bin/blood run
hello from hello
$ /tmp/hello-blood
hello from hello
```

## Pitfalls

- The installer verifies SHA256SUMS.txt fail-closed before extracting, so a tampered or missing checksum file refuses the install.
- Blood is not on /usr/local/bin: call /home/ubuntu/.blood/bin/blood or add that directory to PATH.
- blood test prints `ok listed=... passed=1 failed=0`; check passed=1 and failed=0, not just exit code 0.

## Verification

```sh
$ /home/ubuntu/.blood/bin/blood --version
blood 0.0.22 (#22a8a91f, store vintage #97d9c993)
$ cd /home/ubuntu/trials/blood/hello && ~/.blood/bin/blood test
ok listed=0 picked=1 executed=0 passed=1 failed=0 skipped=0 refused=0 cached=1
```

## Tool: blood-project-check

- blood-project-check | checks that a directory is a Blood package (package.blood + main.blood with an entry and a test) | blood-project-check DIR | arg=dir path yes Project directory to check
MD
cat > "$T/blood_check_body.rt" <<'RT'
use std::fs;

pub fn run(args: &Vec<String>) -> Option<String> {
    if args.is_empty() { return None; }
    let dir = &args[0];
    let pkg = format!("{}/package.blood", dir);
    let mainfn = format!("{}/main.blood", dir);
    let md = match fs::metadata(&pkg) { Ok(m) => m, Err(_) => return Some(format!("MISSING Blood package: {}", pkg)) };
    if !md.is_file() { return Some(format!("NOT A FILE: {}", pkg)); }
    let m2 = match fs::metadata(&mainfn) { Ok(m) => m, Err(_) => return Some(format!("MISSING entry source: {}", mainfn)) };
    let pkg_text = match fs::read_to_string(&pkg) { Ok(t) => t, Err(_) => String::new() };
    let main_text = match fs::read_to_string(&mainfn) { Ok(t) => t, Err(_) => String::new() };
    let has_test = main_text.contains("test \"");
    let has_entry = pkg_text.contains("entry:");
    Some(format!("Blood project ok: {} (package {} bytes, main {} bytes, entry={}, tests={})", dir, md.len(), m2.len(), has_entry, has_test))
}
RT
# attach the real body to the record's tool line via --tool (name | desc | usage | args | body-file)
$B skill from-work blood-install --record "$T/blood-install-record.md" --dir "$W/.skills" \
  --tool "blood-project-check | checks that a directory is a Blood package | blood-project-check DIR | arg=dir path yes Project directory to check | $T/blood_check_body.rt" > "$T/fw.out" 2>&1; rc=$?
[ "$rc" = 0 ] && grep -q '^10 passed, 0 failed$' "$T/fw.out" && ok "skill from-work produces a skill that passes skill check (10 passed)" || { bad "from-work rc=$rc"; cat "$T/fw.out"; }

S="$W/.skills/blood-install"
[ -f "$S/SKILL.md" ] && ok "SKILL.md written" || bad "no SKILL.md"
grep -q '^name: blood-install$' "$S/SKILL.md" && grep -q '^description: Use when you need the Blood language compiler' "$S/SKILL.md" && ok "frontmatter: name + triggering description" || bad "frontmatter name/desc"
grep -qx 'tags: \[blood, toolchain, install, verify\]' "$S/SKILL.md" && grep -qx 'tools: \[blood-project-check\]' "$S/SKILL.md" && grep -qx 'version: 1.0.0' "$S/SKILL.md" && ok "frontmatter: version, tags, declared tools" || { bad "frontmatter tags/tools"; head -8 "$S/SKILL.md"; }
grep -q '^## When to Use$' "$S/SKILL.md" && ok "has ## When to Use" || bad "no When to Use"
grep -q '^## Procedure$' "$S/SKILL.md" && grep -qE '^1\. Run `/tmp/blood-install\.sh --version 0\.0\.22`$' "$S/SKILL.md" && grep -qE 'Run `cd /home/ubuntu/trials/blood/hello && ~/.blood/bin/blood test`' "$S/SKILL.md" && ok "numbered procedure uses the real commands from the record" || { bad "procedure"; sed -n '/## Procedure/,/^$/p' "$S/SKILL.md" | head; }
grep -q '^Installed blood 0\.0\.22 to' "$S/SKILL.md" && grep -q '^hello from hello$' "$S/SKILL.md" && ok "real command output kept in SKILL.md" || bad "real outputs"
grep -q '^## Pitfalls$' "$S/SKILL.md" && grep -q 'verifies SHA256SUMS.txt fail-closed' "$S/SKILL.md" && grep -q 'not on /usr/local/bin' "$S/SKILL.md" && ok "pitfalls section carries the learned gotchas" || bad "pitfalls"
grep -q '^## Verification$' "$S/SKILL.md" && grep -q 'confirm exit code 0' "$S/SKILL.md" && ok "verification section present" || bad "verification"
grep -q '^## References$' "$S/SKILL.md" && ok "references section present" || bad "references section"
[ -f "$S/references/create-and-test-the-hello-project.md" ] && [ -f "$S/references/pitfalls.md" ] && grep -q 'blood run' "$S/references/create-and-test-the-hello-project.md" && ok "references/ keeps the detail pages" || bad "references files"
grep -q '^# Create and test the hello project$' "$S/references/create-and-test-the-hello-project.md" && ok "reference page has its own heading" || bad "reference heading"
# no output line was ever mistaken for a command
! grep -qE 'Run `(blood 0\.0\.22|ok listed=|hello from hello|Installed blood)' "$S/SKILL.md" && ok "parser never mistakes command output for a command" || bad "output parsed as command"

# matched tool: Rattle-native, generated, checked, promoted by from-work
[ -f "$S/tools/blood-project-check.rattle" ] && [ -x "$S/tools/blood-project-check.bin" ] && [ -f "$S/tools/blood-project-check.meta" ] && [ -f "$S/tools/blood-project-check_test.rt" ] && ok "skill ships with its tool: .rattle + .bin + .meta + _test.rt" || bad "skill tool files"
grep -q 'pub fn run(' "$S/tools/blood-project-check.rattle" && [ ! -e "$S/tools/blood-project-check.lua" ] && ok "skill tool is Rattle source, no Lua" || bad "skill tool source"
[ -f "$T/shared/blood-project-check.rattle" ] && [ -x "$T/shared/blood-project-check.bin" ] && grep -q '^blood-project-check\.rattle |' "$T/shared/INDEX.md" && ok "skill tool promoted to shared dir + INDEX" || { bad "skill tool promoted"; cat "$T/shared/INDEX.md" 2>&1; }
# the tool runs natively on the real hello project, with no PATH
out=$(cd "$W" && env -i HOME="$T/home" PATH=/nonexistent "$B" tool call --dir "$S/tools" blood-project-check /home/ubuntu/trials/blood/hello); rc=$?
[ "$rc" = 0 ] && echo "$out" | grep -q 'Blood project ok: /home/ubuntu/trials/blood/hello' && echo "$out" | grep -q 'entry=true, tests=true' && ok "skill tool runs natively and checks the real Blood project" || { bad "skill tool run rc=$rc"; echo "$out"; }
out=$(cd "$W" && env -i HOME="$T/home" PATH=/nonexistent "$B" tool call --dir "$S/tools" blood-project-check "$T/nonexistent" 2>&1); rc=$?
[ "$rc" = 0 ] && echo "$out" | grep -q 'MISSING Blood package' && ok "skill tool reports a non-project directory plainly" || { bad "skill tool negative rc=$rc"; echo "$out"; }

# discoverable and loadable
out=$($B skill list --dir "$W/.skills"); echo "$out" | grep -q '^blood-install | 1\.0\.0 | Use when you need the Blood language' && ok "skill list shows the new skill" || { bad "skill list"; echo "$out"; }
out=$($B skill search --dir "$W/.skills" blood compiler); echo "$out" | grep -q '^blood-install |' && ok "skill search 'blood compiler' finds it" || { bad "skill search"; echo "$out"; }
HARNESS_BIN=${HARNESS_BIN:-$HERE/../rattle-harness/rattle_harness}
if [ -x "$HARNESS_BIN" ]; then
  out=$("$HARNESS_BIN" -p "install blood and test it" --skill blood-install --cwd "$W" 2>&1);
  echo "$out" | grep -q '^\[SKILL: blood-install\]$' && echo "$out" | grep -q '^## Procedure$' && echo "$out" | grep -q 'blood-project-check' && ok "harness --skill blood-install loads the full SKILL.md (procedure + tools)" || { bad "harness skill load"; echo "$out" | head -5; }
  out=$("$HARNESS_BIN" skill check "$S" 2>&1); rc=$?
  [ "$rc" = 0 ] && echo "$out" | grep -q '^10 passed, 0 failed$' && ok "harness skill check agrees (10 passed)" || bad "harness check rc=$rc"
  out=$("$HARNESS_BIN" skill list --dir "$W/.skills"); echo "$out" | grep -q '^blood-install |' && ok "harness skill list finds it" || bad "harness list"
fi

# refusals / edge cases
$B skill from-work blood-install --record "$T/blood-install-record.md" --dir "$W/.skills" >/dev/null 2>&1; [ $? = 2 ] && ok "from-work refuses to overwrite an existing skill (rc 2)" || bad "overwrite"
$B skill from-work bad_name --record "$T/blood-install-record.md" --dir "$W/.skills" >/dev/null 2>&1; [ $? = 2 ] && ok "from-work rejects bad name" || bad "bad name"
: > "$T/empty.md"; $B skill from-work empty-skill --record "$T/empty.md" --dir "$W/.skills" >/dev/null 2>&1; [ $? = 2 ] && ok "from-work refuses an empty record" || bad "empty record"
$B skill from-work nofile --record "$T/nope.md" --dir "$W/.skills" >/dev/null 2>&1; [ $? = 2 ] && ok "from-work refuses a missing record" || bad "missing record"
printf '# Only a title\n\nJust words, no commands or bullets.\n' > "$T/bare.md"; $B skill from-work bare --record "$T/bare.md" --dir "$W/.skills" >/dev/null 2>&1
[ $? = 2 ] && [ ! -e "$W/.skills/bare" ] && ok "from-work refuses a record with nothing to turn into a skill" || bad "bare record"
# a record with no Tools section still validates (no tools required)
printf '# Restart a stuck service\n\nwhen: A systemd service on the server is stuck and you need it running again cleanly.\n\n## Steps\n\n```sh\n$ systemctl restart demo.service\n$ systemctl is-active demo.service\nactive\n```\n\n## Pitfalls\n\n- Always check is-active after restart; exit 0 from restart alone is not proof.\n' > "$T/svc.md"
$B skill from-work svc-restart --record "$T/svc.md" --dir "$W/.skills" > "$T/svc.out" 2>&1; rc=$?
[ "$rc" = 0 ] && grep -q '^10 passed, 0 failed$' "$T/svc.out" && [ ! -e "$W/.skills/svc-restart/tools" ] && [ -f "$W/.skills/svc-restart/references/pitfalls.md" ] && ok "record without tools: still a valid full skill, no tools/ dir" || { bad "svc rc=$rc"; cat "$T/svc.out"; }
# --no-promote: tool built + checked in skill/tools but not promoted
$B skill from-work blood-install-np --record "$T/blood-install-record.md" --dir "$W/.skills" --no-promote \
  --tool "blood-project-check | checks that a directory is a Blood package | blood-project-check DIR | arg=dir path yes Project directory to check | $T/blood_check_body.rt" > "$T/np.out" 2>&1; rc=$?
[ "$rc" = 0 ] && [ -x "$W/.skills/blood-install-np/tools/blood-project-check.bin" ] && ok "--no-promote builds the tool inside the skill only" || { bad "no-promote rc=$rc"; tail -5 "$T/np.out"; }
# a tool with a compile error makes from-work report failure (not a silent pass)
printf 'this is not rattle\n' > "$T/badbody.rt"
$B skill from-work badtool --record "$T/svc.md" --dir "$W/.skills" --tool "bt | bad tool | bt x | arg=x string yes X | $T/badbody.rt" > "$T/bt.out" 2>&1; rc=$?
[ "$rc" != 0 ] && grep -qi 'failed to compile' "$T/bt.out" && ok "from-work fails loudly when a declared tool does not compile" || { bad "badtool rc=$rc"; tail -5 "$T/bt.out"; }

# ── tool new (the quick scaffold) still validates and writes a compiled tool ──
$B tool new quick --description "quick helper" --usage "quick text" >/dev/null 2>&1
[ -f "$W/.tools/quick.rattle" ] && [ -x "$W/.tools/quick.bin" ] && ok "tool new quick scaffold: .rattle + native .bin" || bad "quick scaffold"
$B tool call quick ok 2>&1 | grep -qx 'ok' && ok "quick scaffold runs" || bad "quick run"

echo "skill-from-work: $P passed, $F failed"
[ "$F" = "0" ]
