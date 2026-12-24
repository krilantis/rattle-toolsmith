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
- blood-project-check | checks that a directory is a Blood package (package.blood + main.blood with an entry and a test) | blood-project-check DIR | arg=dir path yes Project directory to check | proof/blood_project_check_body.rt
