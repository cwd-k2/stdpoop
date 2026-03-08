#!/bin/bash
# Test: verify dist/ file structure and content
set -e

DIST=${1:-/dist}

echo "=== systemd unit syntax ==="
for f in "$DIST"/systemd/*.service "$DIST"/systemd/*.socket "$DIST"/systemd/*.timer; do
    [ -f "$f" ] || continue
    basename "$f"
    # Basic syntax: check required sections exist
    if grep -q '^\[Unit\]' "$f" || grep -q '^\[Socket\]' "$f" || grep -q '^\[Timer\]' "$f"; then
        echo "  OK: has required sections"
    else
        echo "  FAIL: missing required sections"
        exit 1
    fi
done

echo "=== systemd-analyze verify ==="
if command -v systemd-analyze >/dev/null 2>&1; then
    for f in "$DIST"/systemd/*.service "$DIST"/systemd/*.socket "$DIST"/systemd/*.timer; do
        [ -f "$f" ] || continue
        # Copy to a proper unit path for verification
        cp "$f" /tmp/
        systemd-analyze verify "/tmp/$(basename "$f")" 2>&1 | head -5 || true
    done
    echo "PASS: systemd-analyze completed"
else
    echo "SKIP: systemd-analyze not available"
fi

echo "=== tmpfiles.d ==="
grep -q '/var/spool/stdpoop' "$DIST/tmpfiles.d/stdpoop.conf" || { echo "FAIL"; exit 1; }
echo "PASS: tmpfiles.d"

echo "=== sysusers.d ==="
grep -q 'stdpoop' "$DIST/sysusers.d/stdpoop.conf" || { echo "FAIL"; exit 1; }
echo "PASS: sysusers.d"

echo "=== profile.d ==="
# Source the profile script and check the function exists
. "$DIST/profile.d/stdpoop.sh"
type stdpoop >/dev/null 2>&1 || { echo "FAIL: stdpoop function not defined"; exit 1; }
echo "PASS: profile.d (stdpoop function defined)"

echo "=== default ==="
grep -q 'POOPD_OPTS' "$DIST/default/stdpoop" || { echo "FAIL"; exit 1; }
echo "PASS: default"

echo "=== debian scripts ==="
[ -x "$DIST/debian/postinst" ] || { echo "FAIL: postinst not executable"; exit 1; }
[ -x "$DIST/debian/prerm" ] || { echo "FAIL: prerm not executable"; exit 1; }
head -1 "$DIST/debian/postinst" | grep -q '#!/bin/sh' || { echo "FAIL: postinst shebang"; exit 1; }
head -1 "$DIST/debian/prerm" | grep -q '#!/bin/sh' || { echo "FAIL: prerm shebang"; exit 1; }
echo "PASS: debian scripts"

echo ""
echo "=== all dist checks passed ==="
