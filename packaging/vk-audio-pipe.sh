#!/bin/sh
# Decoder never opens ALSA. aplay owns the device and is allowed to close it.
set -u
umask 077
input=$1
fifo=/tmp/vkstation-pcm-$$
decoder=
player=
cleanup() {
    trap '' TERM INT HUP
    [ -z "$decoder" ] || kill -TERM "$decoder" 2>/dev/null || true
    [ -z "$player" ] || kill -TERM "$player" 2>/dev/null || true
    [ -z "$decoder" ] || wait "$decoder" 2>/dev/null || true
    [ -z "$player" ] || wait "$player" 2>/dev/null || true
    rm -f "$fifo"
}
trap 'cleanup; exit 143' TERM INT HUP
trap cleanup EXIT
mkfifo "$fifo" || exit 1
/usr/bin/aplay -q -D default -t raw -f S16_LE -c 2 -r 48000 < "$fifo" &
player=$!
LD_LIBRARY_PATH=/system/vendor/quasar:/system/vendor/quasar/libs \
    /system/vendor/quasar/maind --gst-launch \
    "filesrc location=$input ! decodebin ! audioconvert ! audioresample ! audio/x-raw,format=S16LE,channels=2,rate=48000 ! filesink location=$fifo" &
decoder=$!
wait "$decoder"
status=$?
decoder=
if [ "$status" -ne 0 ]; then exit "$status"; fi
wait "$player"
status=$?
player=
exit "$status"
