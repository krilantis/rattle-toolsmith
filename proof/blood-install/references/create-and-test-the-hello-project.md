# Create and test the hello project

Source: work record proof/blood-install-work-record.md

$ cd /home/ubuntu/trials/blood/hello && ~/.blood/bin/blood check
ok: check
$ ~/.blood/bin/blood test
ok listed=0 picked=1 executed=0 passed=1 failed=0 skipped=0 refused=0 cached=1
$ ~/.blood/bin/blood run
hello from hello
$ /tmp/hello-blood
hello from hello
