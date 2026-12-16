#!/bin/sh
# Launcher script for Kobo Elipsa 2E via NickelMenu
APP_DIR="/mnt/onboard/.adds/kobo-gemini"
cd "$APP_DIR" || exit 1

# Ensure no previous instance is holding EVIOCGRAB or keeping /tmp/kobo-gemini busy
killall kobo-gemini >/dev/null 2>&1 || true
rm -f /tmp/kobo-gemini

# /mnt/onboard is FAT32 (may lack +x or be mounted noexec), so run from /tmp
cp -f "$APP_DIR/kobo-gemini" /tmp/kobo-gemini
chmod +x /tmp/kobo-gemini

/tmp/kobo-gemini >> "$APP_DIR/kobo-gemini.log" 2>&1
RC=$?
echo "kobo-gemini exited with status $RC at $(date)" >> "$APP_DIR/kobo-gemini.log"
