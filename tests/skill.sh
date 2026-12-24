#!/bin/bash
# skill check/new tests + byte parity against the original skillsmith check-skill.sh.
set -u
HERE=$(cd "$(dirname "$0")/.." && pwd)
B=${BIN:-$HERE/rattle_toolsmith}
ORIG=$HERE/tests/orig/skillsmith/scripts/check-skill.sh
T=$(mktemp -d /tmp/ts-skill.XXXXXX); trap "rm -rf \"$T\"" EXIT
P=0; F=0
ok() { P=$((P+1)); echo "ok   $1"; }
bad() { F=$((F+1)); echo "FAIL $1"; }

# 1) byte parity of `skill check` on every real/valid skill dir available
for d in "$HERE/tests/orig/skillsmith" "$HERE/tests/orig/lua-toolsmith" "$HERE/../rattle-harness/skills/skillsmith" "$HERE/../rattle-harness/skills/lua-toolsmith"; do
  [ -d "$d" ] || continue
  bash "$ORIG" "$d" > "$T/a.out" 2>&1; arc=$?
  "$B" skill check "$d" > "$T/b.out" 2>&1; brc=$?
  if diff -q "$T/a.out" "$T/b.out" >/dev/null && [ "$arc" = "$brc" ]; then ok "skill check identical to check-skill.sh: $(basename "$d")"; else bad "skill check differs: $d (rc $arc/$brc)"; diff "$T/a.out" "$T/b.out" | head -8; fi
done

# 2) parity on invalid fixtures for every check line
mk() { mkdir -p "$T/$1"; printf "%b" "$2" > "$T/$1/SKILL.md"; }
mk empty-skill ""
mk bad-name '---\nname: Bad_Name\ndescription: x\n---\nbody\n'
mk short-desc '---\nname: short-desc\ndescription: Use when it helps\n---\nbody\n'
mk secret '---\nname: secret\ndescription: Use when you need to lint code quickly and safely today\n---\napi_key: abcdef1234567890\n'
mk token '---\nname: token\ndescription: Use when you need to lint code quickly and safely today\n---\nauthorization: token=abcd1234efgh\n'
mk keyprefix '---\nname: keyprefix\ndescription: Use when you need to lint code quickly and safely today\n---\nkey sk-abcdefghijklmnop1234\n'
mk unguarded '---\nname: unguarded\ndescription: Use when you need to lint code quickly and safely today\n---\nPlease delete the old files now.\n'
mk guarded '---\nname: guarded\ndescription: Use when you need to lint code quickly and safely today\n---\nNever delete files unless the person asks.\n'
mk notrigger '---\nname: notrigger\ndescription: Lints code quickly and safely for you today\n---\nbody\n'
mk quotes "---\nname: \"quotes\"\ndescription: 'Use when you need to lint code quickly and safely today'\n---\nNever delete files.\n"
mk noprobe '---\nname: noprobe\n---\nbody\n'
mkdir -p "$T/longfile"
python3 -c "
lines=['---','name: longfile','description: Use when you need to lint code quickly and safely today','---']+['body line %d'%i for i in range(130)]
open('$T/longfile/SKILL.md','w').write('\n'.join(lines)+'\n')"
for d in empty-skill bad-name short-desc secret token keyprefix unguarded guarded notrigger quotes noprobe longfile; do
  bash "$ORIG" "$T/$d" > "$T/a.out" 2>&1; arc=$?
  "$B" skill check "$T/$d" > "$T/b.out" 2>&1; brc=$?
  if diff -q "$T/a.out" "$T/b.out" >/dev/null && [ "$arc" = "$brc" ]; then ok "skill check identical (fixture $d, rc $arc)"; else bad "skill check differs (fixture $d, rc $arc/$brc)"; diff "$T/a.out" "$T/b.out" | head -8; fi
done

# 3) no SKILL.md dir + missing dir + no arg
mkdir -p "$T/empty-skill"
bash "$ORIG" "$T/empty-skill" > "$T/a.out" 2>&1; arc=$?
"$B" skill check "$T/empty-skill" > "$T/b.out" 2>&1; brc=$?
if diff -q "$T/a.out" "$T/b.out" >/dev/null && [ "$arc" = "$brc" ] && [ "$arc" = "1" ]; then ok "missing SKILL.md identical, rc 1"; else bad "missing SKILL.md"; fi
"$B" skill check "$T/nope" >/dev/null 2>&1; [ $? = 2 ] && ok "skill check on missing dir exits 2" || bad "skill check on missing dir exits 2"
"$B" skill check >/dev/null 2>&1; rc=$?; [ "$rc" = 2 ] && ok "skill check with no arg exits 2" || bad "skill check with no arg exits 2 (rc $rc)"

# 4) skill new: scaffold, validate, refuse overwrite
W="$T/ws"; mkdir -p "$W"; cd "$W"
"$B" skill new demo-skill --description "Summarize a pull request for a busy reviewer" > "$T/new.out" 2>&1; rc=$?
[ "$rc" = 0 ] && grep -q "^10 passed, 0 failed$" "$T/new.out" && [ -f "$W/.skills/demo-skill/SKILL.md" ] && ok "skill new scaffolds + validates (10 passed, 0 failed)" || bad "skill new scaffolds + validates"
grep -q '^description: Use when summarize a pull request for a busy reviewer\.$' "$W/.skills/demo-skill/SKILL.md" && ok "skill new adds Use when trigger prefix" || bad "skill new adds Use when trigger prefix"
"$B" skill new demo-skill --description "again" > "$T/dup.out" 2>&1; rc=$?
[ "$rc" = 2 ] && grep -q "already exists (not overwritten)" "$T/dup.out" && ok "skill new refuses overwrite (rc 2, file kept)" || bad "skill new refuses overwrite"
grep -qi 'summarize a pull request' "$W/.skills/demo-skill/SKILL.md" && ok "skill new did not clobber existing SKILL.md" || bad "skill new did not clobber existing SKILL.md"
"$B" skill new Bad_Name --description "Summarize a pull request for a busy reviewer" >/dev/null 2>&1; [ $? = 2 ] && ok "skill new rejects bad name" || bad "skill new rejects bad name"
"$B" skill new trig --description "Summarize a pull request for a busy reviewer" >/dev/null 2>&1
bash "$ORIG" "$W/.skills/trig" > "$T/a.out" 2>&1 && "$B" skill check "$W/.skills/trig" > "$T/b.out" 2>&1 && diff -q "$T/a.out" "$T/b.out" >/dev/null && ok "new skill passes original validator byte-identically" || bad "new skill passes original validator byte-identically"
"$B" skill new withbody --description "Summarize a pull request for a busy reviewer" --body $'# Custom\n\nBody text.' >/dev/null 2>&1; rc=$?; [ "$rc" = 0 ] && grep -qx '# Custom' "$W/.skills/withbody/SKILL.md" && ok "skill new --body used verbatim" || bad "skill new --body used verbatim"

# 5) harness parity (if the sibling harness binary is present)
HARNESS_BIN=${HARNESS_BIN:-$HERE/../rattle-harness/rattle_harness}
if [ -x "$HARNESS_BIN" ]; then
  mkdir -p "$T/h"; (cd "$T/h" && "$HARNESS_BIN" skill new demo-skill --description "Summarize a pull request for a busy reviewer" > "$T/h.out" 2>&1)
  sed -i "s#$T/h#WS#g" "$T/h.out"; sed "s#$W#WS#g" "$T/new.out" > "$T/m.out"
  if diff -q "$T/h.out" "$T/m.out" >/dev/null && diff -q "$T/h/.skills/demo-skill/SKILL.md" "$W/.skills/demo-skill/SKILL.md" >/dev/null; then ok "skill new output+file identical to rattle_harness"; else bad "skill new differs from rattle_harness"; diff "$T/h.out" "$T/m.out" | head; fi
fi
echo "skill: $P passed, $F failed"
[ "$F" = "0" ]
