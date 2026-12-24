#!/bin/bash
# check-skill.sh <skill-dir> — validator for a skill folder.
# Prints PASS/FAIL lines; exits 0 iff every check passes.
set -u
DIR="${1:-}"
if [ -z "$DIR" ] || [ ! -d "$DIR" ]; then
  echo "usage: check-skill.sh <skill-dir>" >&2
  exit 2
fi
echo "== $DIR"
PASS=0; FAIL=0
ok()  { echo "PASS $1"; PASS=$((PASS+1)); }
bad() { echo "FAIL $1"; FAIL=$((FAIL+1)); }

SKILL="$DIR/SKILL.md"
if [ -f "$SKILL" ]; then ok "SKILL.md exists"; else
  bad "SKILL.md exists"
  echo "---"; echo "$PASS passed, $FAIL failed"; exit 1
fi

NAME=$(awk '/^---$/{c++; next} c==1 && /^name:/{sub(/^name:[[:space:]]*/,""); print; exit}' "$SKILL")
DESC=$(awk '/^---$/{c++; next} c==1 && /^description:/{sub(/^description:[[:space:]]*/,""); print; exit}' "$SKILL")
NAME="$(echo "$NAME" | tr -d '"' | tr -d "'" | xargs)"
DESC="$(echo "$DESC" | tr -d '"' | tr -d "'" | xargs)"

[ -n "$NAME" ] && ok "frontmatter has name" || bad "frontmatter has name"
[ -n "$DESC" ] && ok "frontmatter has description" || bad "frontmatter has description"

FOLDER=$(basename "$DIR")
[ "$NAME" = "$FOLDER" ] && ok "name matches folder name" || bad "name ($NAME) matches folder ($FOLDER)"
echo "$NAME" | grep -qE '^[a-z0-9]+(-[a-z0-9]+)*$' && ok "name is hyphenated lowercase" || bad "name ($NAME) is hyphenated lowercase"

echo "$DESC" | grep -qiE '(^| )Use (when|during|to|before|after|only|the|a|this|a new)' && ok "description has trigger language" || bad "description has trigger language"
W=$(echo "$DESC" | wc -w)
[ "$W" -ge 8 ] && [ "$W" -le 60 ] && ok "description length sane" || bad "description length sane (8-60 words, got $W)"

# Secret scan: look for actual material, not the word.
if grep -qiE '((api[_-]?key|token|password|secret|private[_-]?key)[[:space:]]*[:=][[:space:]]*[^[:space:]#]{8,}|BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY|sk-[a-zA-Z0-9]{16,}|ghp_[a-zA-Z0-9]{16,})' "$SKILL"; then
  bad "no secrets/tokens in SKILL.md"
else
  ok "no secrets/tokens in SKILL.md"
fi

# Action-without-confirmation scan: imperative lines containing destruction/rental
# verbs that are NOT also refusals (no negation on the same line).
BAD=""
while IFS= read -r line; do
  l=$(echo "$line" | tr 'A-Z' 'a-z')
  if echo "$l" | grep -qE '\b(rent|refund|drop|wipe|terminate|destroy|delete|overwrite|deletefile|delete\s+files)\b' \
     && ! echo "$l" | grep -qE '\b(never|don["'"'"']t|do not|must not|no |without|unless|escalat|refuse|forbidden|not |neither|does not|cannot|can["'"'"']t)\b'; then
    BAD="$line"
    break
  fi
done < "$SKILL"
[ -z "$BAD" ] && ok "no unguarded action-without-confirmation language" || bad "unguarded action-without-confirmation language: $BAD"

LINES=$(wc -l < "$SKILL")
[ "$LINES" -le 120 ] && ok "SKILL.md is concise ($LINES lines)" || bad "SKILL.md is concise ($LINES lines > 120)"

echo "---"
echo "$PASS passed, $FAIL failed"
[ "$FAIL" = "0" ]
