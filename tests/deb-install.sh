#!/bin/bash
# Test: build .deb and verify installation
set -e

echo "=== installing cargo-deb ==="
cargo install cargo-deb 2>&1 | tail -1

echo "=== building .deb ==="
cargo deb -p poopd --no-strip 2>&1

DEB=$(find target/debian -name '*.deb' | head -1)
echo "Built: $DEB"

echo "=== .deb contents ==="
dpkg-deb -c "$DEB"

echo "=== verifying expected files ==="
EXPECTED="
usr/bin/poopd
usr/bin/poopcat
usr/bin/stdpoopctl
usr/lib/systemd/system/poopd.service
usr/lib/systemd/system/poopd.socket
usr/lib/systemd/system/poopd@.service
usr/lib/systemd/system/stdpoop-compact.service
usr/lib/systemd/system/stdpoop-compact.timer
usr/lib/tmpfiles.d/stdpoop.conf
usr/lib/sysusers.d/stdpoop.conf
etc/default/stdpoop
etc/profile.d/stdpoop.sh
"

MISSING=0
for f in $EXPECTED; do
    if dpkg-deb -c "$DEB" | grep -q "$f"; then
        echo "  OK: $f"
    else
        echo "  MISSING: $f"
        MISSING=$((MISSING + 1))
    fi
done

if [ "$MISSING" -gt 0 ]; then
    echo "FAIL: $MISSING expected files missing from .deb"
    exit 1
fi

echo ""
echo "=== PASS: .deb package verified ==="
