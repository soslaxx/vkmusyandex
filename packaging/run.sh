#!/bin/sh
set -eu
umask 077
VKSTATION_DIR=/data/opt/vkstation
exec "$VKSTATION_DIR/vkstation" --state-dir "$VKSTATION_DIR/receiver-state" "$@"
