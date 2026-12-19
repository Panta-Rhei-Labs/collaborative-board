#!/bin/sh
# Run once in the repository root. Preserve any existing credentials.
set -euC
umask 077
admin=$(openssl rand -hex 32)
printf 'BOARD_ADMIN_TOKEN=%s\n' "$admin" > .env.sqlite
