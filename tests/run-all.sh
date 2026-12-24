#!/bin/bash
# Runs both test files; prints totals.
set -u
D=$(cd "$(dirname "$0")" && pwd)
rc=0
bash "$D/skill.sh" || rc=1
bash "$D/tool.sh" || rc=1
bash "$D/skill-from-work.sh" || rc=1
bash "$D/integration.sh" || rc=1
exit $rc
