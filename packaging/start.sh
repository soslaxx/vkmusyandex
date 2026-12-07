#!/bin/sh
set -eu
umask 077
# shellcheck source=packaging/service.sh
. /data/opt/vkstation/service.sh
if VKSTATION_PID=$(supervisor_pid); then
    echo "VKStation already running (supervisor pid $VKSTATION_PID)"
    exit 0
fi
if receiver_pid >/dev/null; then
    "$VKSTATION_DIR/stop.sh"
fi
rm -f /run/vkstation-stop
nohup setsid "$VKSTATION_DIR/run.sh" --supervise </dev/null >/tmp/vkstation-supervisor.log 2>&1 &
# A cold start from slow flash can take several seconds to write the pidfile.
VKSTATION_WAIT=0
until VKSTATION_PID=$(supervisor_pid); do
    if [ "$VKSTATION_WAIT" -ge 50 ]; then
        echo 'VKStation supervisor failed; see /tmp/vkstation-supervisor.log' >&2
        exit 1
    fi
    VKSTATION_WAIT=$((VKSTATION_WAIT + VKSTATION_TICK))
    pause_briefly
done
echo "VKStation started (supervisor pid $VKSTATION_PID)"
