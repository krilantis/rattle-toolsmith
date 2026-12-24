---
name: skillsmith
description: Design, write, check and promote a new agent skill file (SKILL.md + scripts) to the shared skills folder (~/.config/rattle-harness/skills/<name>/). Use when you need a reusable procedure the agent should follow in future sessions, or when you want to improve an existing skill.
---

# Skillsmith

Make a skill the way toolsmith makes a tool: keep it small, load-bearing, and checked.

A skill is a folder `<name>/` with one `SKILL.md` (required) plus scripts/tests/assets (optional). Frontmatter is YAML-like:

```
---
name: <hyphenated-name>
description: <one line that names what it is FOR and when to use it (trigger conditions)>
---

# <Title>

<When to use / when not to>

<the procedure — short, numbered, concrete commands>

<safety rails: never print keys, never write unless the task asks, never delete>

<Finish rule: what to run before saying done>
```

## Rules for a good skill
- The description is the trigger line — write it with the conditions ("Use when you ...").
- The body is the procedure, not the explanation. A future agent should be able to follow it without guessing.
- Keep it under ~80 lines. If it needs a long reference, move it to a file next to the SKILL.md and cite it.
- Never embed secrets, tokens, or personal data.
- Never give instructions to run something that isn't read-only unless the task clearly authorises it — write the read-only default and the escalation path explicitly.
- One skill, one job. Do not fold in a second procedure.
- Be explicit about what the skill should refuse (e.g. "don't rent, create, or delete anything unless the user has explicitly authorised it").

## Checking
Before calling a skill done, run the validator:

```sh
bash <skill dir>/scripts/check-skill.sh <skill-dir>
```

The validator:
1. Requires `<name>/SKILL.md` with frontmatter containing `name:` and `description:`.
2. Requires the name to match the folder name and be hyphenated lowercase.
3. Requires the description to start with a verb-ish cue and contain trigger language ("Use when", "Use during", or "Use to").
4. Checks for forbidden content: secrets (`api_key`, `token`, `password`, `secret`, `BEGIN ... PRIVATE KEY`), suspicious URL-shorteners, or instructions that tell agents to delete or rent-without-confirmation.
5. Prints PASS/FAIL per check; exits non-zero on any FAIL.

Then also read the file end-to-end and ask: would a future agent following this verbatim do the right thing? If no, fix it before saying done.

## Promoting
A skill is promoted by having its folder in `~/.config/rattle-harness/skills/<name>/` (the agent runtime scans that folder). If it duplicates an existing skill, update in place or create a clearly distinct name rather than fork-fighting.

## Finish rule
In your final answer, say: skills made, skills updated, what each does, what the validator printed, and what remains unverified.
