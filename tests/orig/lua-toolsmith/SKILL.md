---
name: lua-toolsmith
description: When a task needs a small helper (parser, converter, checker, batch op), write it as a quick Lua script, use it at once, then promote the useful ones to the shared tools folder. Use during any task, before reaching for C++.
---

# Lua toolsmith

Stay all-Lua (use luajit; it is fast). Only consider C++ if a tool is measured too slow in luajit.

## 1. During the task: make the helper, use it now
1. Scratch folder: `<repo>/.lc-tools/` inside a repo, else `~/lc-tools/<task-name>/`. Create it with mkdir -p.
2. First check the shared tools: `cat ~/lc-tools/shared/INDEX.md` (may not exist yet). Reuse a tool if one fits.
3. Write the quick script there (one file, reads args or stdin, prints results, exits non-zero on error).
4. Run it right away: `luajit <scratch>/name.lua args`. Fix and rerun until it does the job. Do not polish yet.
5. Do not edit the user's repo files by hand when the helper can do the batch op; never commit `.lc-tools/` (add it to .git/info/exclude).

## 2. After the task: refine the useful ones
Keep only tools you would use again. For each:
1. Rewrite to the house standard (read the lua-house-standard skill): module shape, no globals, no forbidden constructs, error() on bad input.
2. Write `name_test.lua` next to it. It asserts real examples and exits non-zero on failure. It is run by full path (`luajit /abs/name_test.lua`), so load the tool from the test's own folder (`arg[0]`), not from the current folder.
3. Run the lua-checks skill (hlcheck on both files) until it prints PASS. Use the lua-docs skill for any library function you are unsure of.
4. Promote: `bash <skill dir>/scripts/promote.sh <scratch>/name.lua "one-line description" "usage example"`
   promote.sh runs hlcheck and name_test.lua, then copies both to the shared folder and appends one line to INDEX.md. It refuses if a check fails.

## 3. Shared tools folder
`~/lc-tools/shared/` (override with LC_TOOLS_SHARED). `INDEX.md` has one line per tool: `name.lua | what it does | usage`.
Promoting an existing name replaces its index line and keeps the old file as `name.lua.bak-<time>`; nothing is deleted.

## Finish rule
In your final answer list: tools made, which were promoted, and the INDEX.md line of each.
