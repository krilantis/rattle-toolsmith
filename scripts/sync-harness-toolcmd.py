#!/usr/bin/env python3
"""Regenerate ../rattle-harness/src/tool_cmd.rs from this repo's src/main.rs (tool sections only).

Usage: python3 scripts/sync-harness-toolcmd.py [HARNESS_DIR]
"""
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
HARNESS = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(ROOT), "rattle-harness")
src = open(os.path.join(ROOT, "src", "main.rs")).read()

def between(s, a, b):
    i = s.index(a); j = s.index(b)
    return s[i:j]

head = src[:src.index("// ── skillsmith: validator (port of check-skill.sh)")]
version = between(src, "// ── #2/#4/#5: versioning", "// ── skillsmith #2: skill list")
helpers = between(src, "fn tool_name_ok(name: &str) -> bool {", "// ── Rattle toolchain")
tools = between(src, "// ── Rattle toolchain", "// ── skillsmith: from-work")
entry = src[src.index("pub fn tool_usage() -> &'static str {"):src.index("fn run_skill_cmd_ext(args: &[String]) -> i32 {")]
# keep run_tool_cmd from main.rs but make it public + harness usage text
entry = entry.replace('"usage: rattle_toolsmith tool ', '"usage: rattle_harness tool ')
entry = entry.replace('fn run_tool_cmd(args: &[String]) -> i32 {',
                      '/// Single entry point: `rattle_harness tool ...` (args are everything after `tool`).\npub fn run_tool_cmd(args: &[String]) -> i32 {', 1)
body = head + version + helpers + tools + entry
i0 = body.index("// rattle_toolsmith"); i1 = body.index("use std::env;")
header = '''// tool_cmd.rs — drop-in Rattle module: Rattle-native `tool` subcommand for rattle_harness.
//
// Generated from rattle-toolsmith 0.3.0 src/main.rs by scripts/sync-harness-toolcmd.py
// (tool sections only): same behaviour as the standalone `rattle_toolsmith tool ...`.
//   1) main.rs: mod tool_cmd;
//   2) main(): if args.len() >= 2 && args[1] == "tool" { exit(tool_cmd::run_tool_cmd(&args[2..])); }
//
// tool new   writes NAME.rattle + NAME_test.rt + NAME.meta + launcher NAME and compiles NAME.bin
//            with the prebuilt Rattle toolchain (no Lua).
// tool check compiles with rattle, runs the native test, validates NAME.meta.
// tool promote builds/tests, installs source+test+meta+NAME.bin to $LC_TOOLS_SHARED, .bak-<time>.
// tool call  validates args vs NAME.meta then execs NAME.bin directly (no shell, no PATH, no Lua).
// tool index / tool search  regenerate/verify INDEX.md from *.meta and rank entries.
//
// Needs: rattle at $RATTLE_BIN, /opt/rattleup/bin/rattle or /usr/local/bin/rattle plus the
// prebuilt toolchain under /opt/rattleup/toolchain/root (override $RATTLE_TOOLCHAIN_ROOT).

'''
body = body[:i0] + header + body[i1:]
body = body.replace('rattle_toolsmith tool check', 'rattle_harness tool check').replace('rattle_toolsmith tool promote', 'rattle_harness tool promote')
out = os.path.join(HARNESS, "src", "tool_cmd.rs")
open(out, "w").write(body)
print("wrote", out, len(body.splitlines()), "lines")
