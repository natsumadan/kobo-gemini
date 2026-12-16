#!/bin/sh
# Launcher script for Kobo Elipsa 2E via NickelMenu
APP_DIR="/mnt/onboard/.adds/kobo-gemini"
cd "$APP_DIR" || exit 1

# /mnt/onboard is FAT32 (may lack +x or be mounted noexec), so run from /tmp
cp -f "$APP_DIR/kobo-gemini" /tmp/kobo-gemini
chmod +x /tmp/kobo-gemini

# Note: Do NOT SIGSTOP nickel — Kobo's sickel watchdog will kill/restart nickel
# after ~60s if nickel stops responding. EVIOCGRAB in kobo-gemini already blocks
# nickel from receiving touches while the app is open.
/tmp/kobo-gemini >> "$APP_DIR/kobo-gemini.log" 2>&1
RC=$?
echo "kobo-gemini exited with status $RC at $(date)" >> "$APP_DIR/kobo-gemini.log"

# Ask Nickel to redraw its UI if qndb is available
if command -v qndb >/dev/null 2>&1; then
    qndb -m pwrSleep 0 >/dev/null 2>&1 || true
fi
