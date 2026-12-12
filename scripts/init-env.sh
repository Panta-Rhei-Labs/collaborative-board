#!/bin/sh
# Run from the repository root. Noclobber preserves the existing volume credentials.
set -euC
umask 077
db=$(openssl rand -hex 32)
app=$(openssl rand -hex 32)
admin=$(openssl rand -hex 32)
printf 'BOARD_DB_PASSWORD=%s\nBOARD_APP_PASSWORD=%s\nBOARD_ADMIN_TOKEN=%s\n' "$db" "$app" "$admin" > .env
