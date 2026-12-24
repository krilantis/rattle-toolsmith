---
name: blood-install
description: Use when you need the Blood language compiler (anomalyco/blood) installed on a Linux x86_64 server and want to confirm it actually builds and runs a project.
version: 1.0.0
tags: [blood, toolchain, install, verify]
tools: [blood-project-check]
---

# Install and test the Blood compiler toolchain

## When to Use
You need the Blood language compiler (anomalyco/blood) installed on a Linux x86_64 server and want to confirm it actually builds and runs a project.

## Procedure
1. Run `/tmp/blood-install.sh --version 0.0.22`
2. Run `/home/ubuntu/.blood/bin/blood --version`
3. Run `ls -la /home/ubuntu/.blood/toolchains/v0.0.22`
4. Run `cd /home/ubuntu/trials/blood/hello && ~/.blood/bin/blood check`
5. Run `~/.blood/bin/blood test`
6. Run `~/.blood/bin/blood run`
7. Run `/tmp/hello-blood`
8. Run `/home/ubuntu/.blood/bin/blood --version`
9. Run `cd /home/ubuntu/trials/blood/hello && ~/.blood/bin/blood test`

## Commands and Real Output
```sh
$ /tmp/blood-install.sh --version 0.0.22
Installed blood 0.0.22 to /home/ubuntu/.blood/toolchains/v0.0.22
Set default toolchain to 0.0.22 (/home/ubuntu/.blood/bin/blood)
```
```sh
$ /home/ubuntu/.blood/bin/blood --version
blood 0.0.22 (#22a8a91f, store vintage #97d9c993)
```
```sh
$ ls -la /home/ubuntu/.blood/toolchains/v0.0.22
blood  blood-dev  std-store/
```
```sh
$ cd /home/ubuntu/trials/blood/hello && ~/.blood/bin/blood check
ok: check
```
```sh
$ ~/.blood/bin/blood test
ok listed=0 picked=1 executed=0 passed=1 failed=0 skipped=0 refused=0 cached=1
```
```sh
$ ~/.blood/bin/blood run
hello from hello
```
```sh
$ /tmp/hello-blood
hello from hello
```
```sh
$ /home/ubuntu/.blood/bin/blood --version
blood 0.0.22 (#22a8a91f, store vintage #97d9c993)
```

## Pitfalls
- The installer verifies SHA256SUMS.txt fail-closed before extracting, so a tampered or missing checksum file refuses the install.
- Blood is not on /usr/local/bin: call /home/ubuntu/.blood/bin/blood or add that directory to PATH.
- blood test prints `ok listed=... passed=1 failed=0`; check passed=1 and failed=0, not just exit code 0.

## Verification
- Run `/home/ubuntu/.blood/bin/blood --version` and confirm exit code 0.
- Run `cd /home/ubuntu/trials/blood/hello && ~/.blood/bin/blood test` and confirm exit code 0.

## References
- `references/create-and-test-the-hello-project.md` — Create and test the hello project
- `references/pitfalls.md` — Pitfalls
- `tools/` — Rattle source tools that go with this skill (see frontmatter `tools:`)

