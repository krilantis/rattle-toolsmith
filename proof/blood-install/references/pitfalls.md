# Pitfalls

Source: work record proof/blood-install-work-record.md

- The installer verifies SHA256SUMS.txt fail-closed before extracting, so a tampered or missing checksum file refuses the install.
- Blood is not on /usr/local/bin: call /home/ubuntu/.blood/bin/blood or add that directory to PATH.
- blood test prints `ok listed=... passed=1 failed=0`; check passed=1 and failed=0, not just exit code 0.
