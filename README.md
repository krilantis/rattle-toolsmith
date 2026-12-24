# rattle-toolsmith

A **Rattle-native** skillsmith + toolsmith in one CLI binary: `rattle_toolsmith`.

- **skillsmith** — validate, scaffold, list and search skills, and turn a finished job's work record into a
  complete, validated skill folder (SKILL.md + references + matched tools).
- **toolsmith** — create, check, promote, call, index and search small Rattle programs compiled to native
  binaries. `tool new` emits Rust-dialect Rattle source and compiles it on the spot (about 25–40 ms). No Lua,
  no interpreter, no shell on the tool path.

- Sibling repo: **rattle-harness** (https://github.com/krilantis/rattle-harness) — an agent harness that carries
  the same `tool ...` subcommand (generated from this repo's `src/main.rs`) and bundles the skillsmith skill.
- Public library of finished skills/tools: **rattle-library** (https://github.com/krilantis/rattle-library).
- **There is no separate "rattle-skillsmith" repo.** The skillsmith ships here (`rattle_toolsmith skill ...`) and
  inside rattle-harness. Nobody needs to hunt for a third repository.

## Why it is interesting

Rattle (https://github.com/anthropics/rattle) is a Rust-like systems language with proof-checked memory safety.
This tool treats a coding agent's helper scripts as real compiled programs: `tool new greet` writes a small
Rattle source file, a native test crate, a `NAME.meta` argument schema, a launcher, and compiles `NAME.bin` with
`rattle build --unproved` before the command returns — so the next command (or the agent's next bash call) runs a
native binary. `tool promote` versions it into a shared tools directory with a generated `INDEX.md`. `skill
from-work` goes one step further: hand it a markdown record of work that actually ran (commands + their real
output) and it produces a full skill folder in the maker's format, generating and promoting any tools the record
declares.

Legacy Lua tools are refused everywhere on the tool path (`tool check`, `promote`, `call`): they are never run,
never executed as a fallback, and the error message says so. Existing `.lua` files on disk are left untouched.

## Install / build

```sh
./build.sh                 # builds ./rattle_toolsmith (about 0.3 s, 0 warnings)
./build.sh /tmp/out-bin    # optional output path
```

Requirements (Linux x86-64): a prebuilt **Rattle toolchain**. The scripts default to `/opt/rattleup` (the
`rattleup` binary distribution: `bin/rattle` + `toolchain/root/bazel-out/k8-fastbuild/bin/library/*.rti|*.rtc|*.rto`).
`rattle` must be at `/opt/rattleup/bin/rattle` or `/usr/local/bin/rattle` (or `$RATTLE_BIN`; library root
`$RATTLE_TOOLCHAIN_ROOT`). `gcc` and `bash` are needed to build the binary itself.

`build.sh` links an unproved binary through the manual FFI path (`rattle-run` cannot resolve foreign calls):
`rattle object --baseline` → `rattle imports` → `gcc -no-pie imports.o -o image` → `rattle link --unproved
--image image`. The binary links only libc. Its foreign calls are plain libc process functions declared in
`unsafe extern "C"` (`pipe`, `fork`, `setsid`, `dup2`, `close`, `open`, `execv`, `execvp`, `waitpid`, `_exit`,
`kill`, `poll`, `read`, `chdir`, `symlink`) — no libz, no Lua, no other library.
Generated tools themselves need **none** of that: they are pure-std Rattle (no foreign calls) compiled by
`rattle build --unproved`, so the toolchain alone is the runtime dependency of the tool path.

## Quickstart

```sh
cd /tmp/work

# 1. make a native tool for this job; it is compiled immediately
rattle_toolsmith tool new wordcount \
  --description "counts words in text" \
  --usage "wordcount some text" \
  --arg "text string yes Text to count"
# Wrote .tools/wordcount.rattle
# Wrote .tools/wordcount_test.rt
# Wrote .tools/wordcount.meta
# Wrote .tools/wordcount
# Built .tools/wordcount.bin (native Rattle, 27 ms)      <- sample output, timing varies

wordcount some text              # .tools/wordcount -> .tools/wordcount.bin
rattle_toolsmith tool check .tools/wordcount.rattle      # sample output: 7 passed, 0 failed

# 2. promote it to the shared dir (written source + meta + native binary + INDEX)
LC_TOOLS_SHARED=/tmp/work/shared rattle_toolsmith tool promote wordcount
# sample output:
# built wordcount in 39 ms, tests passed (36 ms)
# PROMOTED wordcount.rattle -> /tmp/work/shared
rattle_toolsmith tool call --dir .tools wordcount hello world    # "hello world"
rattle_toolsmith tool search --shared /tmp/work/shared word      # ranks INDEX rows
```

A tool with real logic uses `--body-file` (a Rattle body for `pub fn run(args: &Vec<String>) -> Option<String>`):

```sh
rattle_toolsmith tool new greet --description "Greets a person" --usage "greet NAME" \
  --arg "name string yes Person to greet" --body-file greet_body.rt
```

```rattle
// greet_body.rt
use std::env;
pub fn run(args: &Vec<String>) -> Option<String> {
    if args.is_empty() { return None; }
    Some(format!("Hello, {}!", args[0]))
}
```

### Skills

```sh
# validate, scaffold, list, search
rattle_toolsmith skill check .skills/my-skill
rattle_toolsmith skill new release-notes --description "Use when writing release notes from merged pull requests"
rattle_toolsmith skill list --dir .skills
rattle_toolsmith skill search --dir .skills release notes
```

### From finished work: `skill from-work`

A **work record** is a plain markdown file captured from a job that actually ran:

```markdown
# Restart a stuck systemd service

when: A systemd unit is stuck in activating and you need it running cleanly again.
tags: [systemd, ops]

## Steps

```sh
$ systemctl restart demo.service
$ systemctl is-active demo.service
active
```

## Pitfalls

- Always check is-active after restart; exit 0 from restart alone is not proof.

## Tools
- service-check | checks a unit is active | service-check UNIT | arg=unit string yes Unit name | service_check_body.rt
```

```sh
LC_TOOLS_SHARED=/tmp/work/shared rattle_toolsmith skill from-work restart-service \
  --record restart.md --dir .skills
# sample output:
# Wrote .skills/restart-service/SKILL.md
# Wrote .skills/restart-service/references/pitfalls.md
# (if the record declares a tool: check PASSes, then PROMOTED <tool>.rattle -> <shared>)
# == .skills/restart-service
# 10 passed, 0 failed
```

The record above is illustrative; `proof/blood-install-work-record.md` is the real one that was run.

What it produces in `<dir>/<name>/` (default dir `<cwd>/.skills`):

- `SKILL.md` with frontmatter `name`, `description` (written as a `Use when ...` trigger line if the record's
  `when:` line is not already one, kept within the validator's 8–60 words), `version: 1.0.0`, `tags`,
  `tools`; then `## When to Use`, a numbered `## Procedure` built from the commands that really ran,
  `## Commands and Real Output`, `## Pitfalls`, `## Verification`, `## References`.
- `references/<slug>.md` for long sections (detail kept out of SKILL.md so the card stays concise).
- `tools/` with one Rattle-native tool per `## Tools` line or `--tool` flag: generated with `tool new`, checked
  with `tool check`, promoted with `tool promote` (unless `--no-promote`, which builds and checks it in place
  only). If a declared tool fails, `skill from-work` exits non-zero.
- Finally it validates the skill with `skill check` and prints the validator's `10 passed, 0 failed`.

The parser never mistakes command output for a command: only `$ cmd` lines inside fenced blocks become procedure
steps, and their following lines are kept as real output. It refuses to overwrite an existing skill, rejects a
bad name, an empty or missing record, and a record with nothing usable (all exit 2, nothing written).

The record's `## Tools` line format is:
`name | description | usage | arg=NAME TYPE yes|no HELP [| arg=...] | body-file.rt` (a `--tool "name | desc | usage
| arg=..."` flag overrides the line of the same name and can attach a body file).

## Shipped proof: `proof/`

`proof/` holds artifacts generated by this tool from real work:

- `proof/blood-install-work-record.md` — the record: installing the Blood compiler (`anomalyco/blood`) 0.0.22 on
  a Linux x86-64 server and checking it with a hello project (real commands and their real output).
- `proof/blood-install/` — the skill `skill from-work` produced from it: `SKILL.md`, `references/`
  (`create-and-test-the-hello-project.md`, `pitfalls.md`), and `tools/blood-project-check.{rattle,_test.rt,meta}`.
  It validates as `10 passed, 0 failed`.
- `proof/blood_project_check_body.rt` — the Rattle body used for the tool.
- `proof/shared/` — the promoted copy plus the generated `INDEX.md` for that one tool.

The tool `blood-project-check` checks that a directory is a Blood package (`package.blood` + `main.blood`, with
an `entry:` and a `test "`), printing `Blood project ok: <dir> (...)`, or `MISSING Blood package: ...`.

Built binaries (`*.bin`) and launchers are not committed — `*.bin` is gitignored. To rebuild the proof tool:

```sh
rattle_toolsmith tool promote blood-project-check --dir proof/blood-install/tools --shared proof/shared
# or run the skill's tool straight from a build:
rattle_toolsmith tool check proof/blood-install/tools/blood-project-check.rattle
```

## CLI reference

```text
rattle_toolsmith tool new NAME [--description T] [--usage U] [--arg "NAME TYPE yes|no HELP"]... [--body-file F] [--dir D]
rattle_toolsmith tool check FILE.rattle | DIR
rattle_toolsmith tool promote NAME [--dir D] [--description T] [--usage U] [--shared D] [--bin-dir D]
rattle_toolsmith tool call [--json] [--dir D] [--timeout S] NAME [--] ARG...
rattle_toolsmith tool index [--shared D] [--check]
rattle_toolsmith tool search [--shared D] WORD...
rattle_toolsmith skill check DIR
rattle_toolsmith skill new NAME --description TEXT [--body TEXT | --body-file FILE] [--dir ROOT]
rattle_toolsmith skill list [--dir ROOT]
rattle_toolsmith skill search [--dir ROOT] WORD...
rattle_toolsmith skill from-work NAME --record FILE [--description T] [--tool "..."]... [--dir ROOT] [--shared D] [--no-promote]
rattle_toolsmith --version | --help
```

Defaults: `--dir` for tools and skills is `<cwd>/.tools` / `<cwd>/.skills`; the shared tools dir is
`$LC_TOOLS_SHARED` or `~/lc-tools/shared`. The toolchain's `rattle` and library root are found via
`$RATTLE_BIN` / `/opt/rattleup/bin/rattle` / `/usr/local/bin/rattle` and `$RATTLE_TOOLCHAIN_ROOT` /
`/opt/rattleup/toolchain/root`.

### Generated tool interface

`tool new` produces `NAME.rattle`:

```rattle
#![dialect(Rust)]
// pub const TOOL_NAME / DESCRIPTION / USAGE
pub fn help_text() -> String { ... }          // generated from NAME.meta
pub fn run(args: &Vec<String>) -> Option<String> { ... }
fn main() -> io::Result<ExitCode> { ... }     // --help/-h prints help_text(); exit 0
```

`Some(text)` → printed with a newline, exit 0. `None` → `usage: USAGE` on stderr, exit 2. The generated `main`
handles `--help`/`-h`. Bodies are pure-std Rattle (`std::fs`, `std::env`, `std::process::exit`, ...) — no foreign
calls, no `--image` link needed. A hyphenated name `my-tool` keeps source `my-tool.rattle`; its test crate is
staged as module `tool` so no file rename is needed.

### `NAME.meta` and `INDEX.md`

`NAME.meta` is flat `key=value`:

```text
name=greet
description=Greets a person
usage=greet NAME
version=0.1.0
arg=name string yes Person to greet
```

- `arg=NAME TYPE yes|no HELP` — types: `string`, `int`, `float`, `bool`, `path`; `yes` required, `no` optional
  (a required arg after an optional one is rejected). Any other type is rejected (`tool new` rc 2, `tool check`
  FAIL, `tool call` rc 2).
- `version=X.Y.Z`. `tool promote` bumps the patch version of an already-promoted shared tool
  (`0.1.0 -> 0.1.1`), rewrites description/usage when `--description` / `--usage` are given, and leaves the
  working copy's meta alone.
- `INDEX.md` is generated from all `*.meta` files in the shared dir, one row per tool:
  `NAME.rattle | description | usage | version | args` where args render as `name:type*` (required) or
  `name:type?` (optional), under the header `# Shared Rattle tools (name | what it does | usage | version | args)
  — generated from *.meta; do not edit by hand`, followed by an append-only `## Changelog`
  (`- YYYYMMDD-HHMMSS | NAME.rattle | version | promoted: description`). `tool index --check` reports whether
  the file is up to date.

### `tool check` rules

Prints one `PASS`/`FAIL` line per rule and `N passed, M failed` (exit 1 on any FAIL; rc 2 for a missing path or
extra args): file exists, Rattle source (`.rattle` or `.rt`, not Lua), test file `<stem>_test.rt` exists, compiles with
`rattle` (in a staging dir outside `.tools`), native test passes (`ok NAME tests`), metadata has description and
usage, arg schema valid, version valid, no Lua shebang / no `luajit` reference. No `luajit`, no Lua checker.

### `tool promote` ordering and exit codes

Builds and tests first (in a temp dir), then: precheck writability of every target and `INDEX.md` (explicit
mode-bit check, plus a probe file in the shared dir), stage every file as `.promote-tmp-*`, back up what is
about to be overwritten as `<file>.bak-<YYYYMMDD-HHMMSS>` (unique suffix if taken), rename the staged files in,
rename `INDEX.md`, remove the temp build dir. A failure in any precheck leaves the shared folder untouched.
Exit codes: 2 bad meta / version / missing tool / legacy Lua / duplicate option / not writable, 3 missing test
file, 4 `rattle` not found, 5 compile failure or Lua/luajit call in the source or test, 6 test failure.
`--bin-dir DIR` additionally places a `DIR/NAME` symlink to `<shared>/NAME.bin` (falls back to a tiny `#!/bin/sh`
launcher if symlink fails).

### `tool call` rules

Resolution order for `NAME.bin`: `<cwd>/.tools` (or `--dir`), then `$LC_TOOLS_SHARED` / `~/lc-tools/shared`.
Never `PATH`, never `.lua`. Before executing, positional args are validated against `NAME.meta`: arity, required
and optional args, type checks (`int`, `float`, `bool` accepts `true|false|1|0`, `path` must be non-empty, others
strings). A **missing** meta is pass-through (hand-installed tool, no schema); an existing but unreadable,
non-regular, non-UTF-8 or malformed meta fails closed (rc 2, tool not executed); a meta with zero `arg=` lines
accepts any number of positionals. Options `--json`, `--dir`, `--timeout` may appear at most once; `--dir` needs a
non-empty value; `-- ""` is an error. The binary is executed directly (`execv`), no shell, so metacharacters and
leading `--` reach the tool verbatim; stdin is `/dev/null`; stdout and stderr are separate pipes. The tool's
exit code is propagated (128+signal number if it was killed by a signal). `--timeout` is 1..1800 s (default 60);
on timeout the process group is killed and the result is rc 124 with `timed_out: true`. `--json` prints one
object: `{tool, path, argv, exit_code, ok, timed_out, stdout, stderr}` (+ `error` when validation failed) and
still exits with the tool's code. A legacy `NAME.lua` is never executed: if no `.bin` is found and a `.lua`
exists, the error says the legacy Lua tool is not used (Rattle-native only).

## Testing

```sh
bash tests/run-all.sh            # skill.sh, tool.sh, skill-from-work.sh, integration.sh
bash tests/tool-call-adversarial.sh   # adversarial suite for `tool call`
```

| Suite | Result | Covers |
| --- | --- | --- |
| `tests/skill.sh` | 26/26 PASS | `skill check` byte-identical to the original `check-skill.sh` on fixtures and real skills; `skill new`; `skill list/search` |
| `tests/tool.sh` | 68/68 PASS | `tool new/check/promote/call/index/search`: files written, native compile, empty `PATH`, fake `luajit` never run, no `.lua`, `--body-file` logic, timeouts, legacy refusal, hyphenated names, quoted usage |
| `tests/skill-from-work.sh` | 33/33 PASS | real Blood install record → complete skill + references + matched native tool that checks a real Blood project; refusals; `--no-promote`; harness interop |
| `tests/integration.sh` | 32/32 PASS | copies the sibling rattle-harness, wires in `integration/tool_cmd.rs`, rebuilds, runs the whole tool flow through `rattle_harness` |
| `tests/tool-call-adversarial.sh` | 46/46 PASS | adversarial `tool call` on both `rattle_toolsmith` and `rattle_harness` (option abuse, bad metas, timeouts, legacy refusal) |

Counted checks: 205 across the five suites.

Caveats: some tests look for the sibling harness at `../rattle-harness` (override with `HARNESS_DIR` or
`HARNESS_BIN`, or skip those few checks when it is absent). `tests/skill.sh` and `tests/skill-from-work.sh`
also call a fixed project path on the author's server (a small Blood hello project) for the "real Blood
project" check; `skill-from-work.sh` creates a record from the shipped text so most of it runs without Blood
installed, but that specific assertion expects that directory to exist. Tests need `bash`, `python3`, `git` and the Rattle toolchain.

## Layout

```text
src/main.rs                         full implementation (~3,000 lines; libc FFI + pure-Rattle std)
build.sh                            object --baseline -> imports.o -> gcc image -> rattle link --image
integration/tool_cmd.rs             copy of the harness `tool` module synced from src/main.rs (identical hash)
scripts/sync-harness-toolcmd.py     regenerate ../rattle-harness/src/tool_cmd.rs from src/main.rs (tool sections)
proof/                              real from-work proof: work record, generated skill, body, promoted copy + INDEX
tests/                              skill.sh, tool.sh, skill-from-work.sh, integration.sh, tool-call-adversarial.sh, run-all.sh
tests/orig/skillsmith/              verbatim original skillsmith skill + check-skill.sh, kept for validator parity
tests/orig/lua-toolsmith/           verbatim original Lua-era skill (kept as a refusal/fixture reference)
LICENSE                             MIT
```

Internal notes, pre-0.3 Lua-era source/test copies and the old Lua checker are kept on disk only, not in git.

## Limitations

- Pre-1.0 (version `0.3.0`). Built with `--unproved`: no Rattle proofs are checked; FFI calls are axioms.
- x86-64 Linux only. `tool new/check/promote` require the Rattle toolchain at runtime.
- Generated tools are one positional-argument `run(args)` function returning one string; no subcommands, no
  structured output beyond that. `tool call` passes stdout/stderr as text (capped buffers in the runner), not
  streaming.
- `tool call` treats a missing `NAME.meta` as no schema (pass-through) for backwards compatibility; only an
  existing malformed meta is refused.
- `skill from-work` builds a skill from a record whose format it parses (headings, `when:`, `tags:`, fenced `$`
  command blocks, bullet lists); a record that does not follow it is rejected rather than guessed at. The
  generated skill is a starting point: read it and fix wording before relying on it.
- Legacy Lua tools already on disk are left untouched (never deleted) and refused by `check`/`promote`/`call`.
- No network access and no background processes; `skill new` is the quick scaffold only.
- `rattle_toolsmith --help` prints usage; `tool --help` / `skill --help` are not accepted (unknown command, rc 2)
  — use the top-level help.
- `integration/tool_cmd.rs` is generated by `scripts/sync-harness-toolcmd.py` (it defaults to the sibling
  `../rattle-harness` checkout, or pass a path). A `file!()` literal in the binary records `src/main.rs`; that is
  a build-time detail only.

## License

MIT — see [LICENSE](LICENSE). Copyright (c) 2026 Bobby Cagle.

Rattle itself is a separate project (https://github.com/anthropics/rattle, Apache-2.0); `rattleup` is an
unofficial binary distribution of it.
