#!/bin/sh
set -eu
xmessage -title PluxaPhase2Fixture 'Authorized disposable X11 test' >/dev/null 2>&1 &
fixture=$!
trap 'kill "$fixture" 2>/dev/null || true' EXIT INT TERM
for i in $(seq 1 30); do
    if xwininfo -root -tree | grep -q PluxaPhase2Fixture; then break; fi
    sleep 1
done
xwininfo -root -tree | grep -q PluxaPhase2Fixture
PLUXA_TEST_X11=1 python3 tests/phase1_smoke.py
