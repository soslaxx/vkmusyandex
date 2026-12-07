#!/bin/sh
set -eu
# shellcheck source=packaging/service.sh
. /data/opt/vkstation/service.sh
touch /run/vkstation-stop
if VKSTATION_PARENT=$(supervisor_pid); then
    kill -TERM "$VKSTATION_PARENT" 2>/dev/null || true
fi
if VKSTATION_CHILD=$(receiver_pid); then
    kill -TERM "$VKSTATION_CHILD" 2>/dev/null || true
fi
VKSTATION_WAIT=0
VKSTATION_KILLED=0
while supervisor_pid >/dev/null || receiver_pid >/dev/null; do
    if [ "$VKSTATION_WAIT" -ge 100 ]; then
        echo 'VKStation is still stopping' >&2
        exit 1
    elif [ "$VKSTATION_WAIT" -ge 80 ] && [ "$VKSTATION_KILLED" -eq 0 ]; then
        # A receiver stuck in ALSA ignores SIGTERM; without this only a reboot recovers.
        echo 'VKStation did not stop in 8 seconds; killing it' >&2
        if VKSTATION_PARENT=$(supervisor_pid); then
            kill -KILL "$VKSTATION_PARENT" 2>/dev/null || true
        fi
        if VKSTATION_CHILD=$(receiver_pid); then
            kill -KILL "$VKSTATION_CHILD" 2>/dev/null || true
        fi
        VKSTATION_KILLED=1
    fi
    VKSTATION_WAIT=$((VKSTATION_WAIT + VKSTATION_TICK))
    pause_briefly
done
rm -f "$VKSTATION_PIDFILE" "$VKSTATION_SUPERVISOR_PIDFILE"
echo 'VKStation stopped'
