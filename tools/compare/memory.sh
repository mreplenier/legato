#!/bin/sh
# memory.sh SCALE: the memory of the native window and of the Go client's
# window (its WebKit processes counted), each opened on SINISTRES repeated
# SCALE times, 11 s in. macOS; the Go client built as serve_bench.py says.
. "$(dirname "$0")/env.sh"
B=$W/bench; mkdir -p $B
"$W/demo" -port 7810 -scale $1 > $B/demo.log 2>&1 &
D=$!
sleep 2
DEV=$(grep "^DSS dev=" $B/demo.log | sed -E 's/DSS dev=([^ ]+) prod=.*/\1/')
for c in native go; do
  mkdir -p $B/cfg-$c; rm -f $B/cfg-$c/ui.json
  printf '{"defaultInstance":"dev","instances":[{"name":"dev","url":"%s","role":"design"}]}\n' "$DEV" > $B/cfg-$c/config.json
done
env HOME=$B LEGATO_CONFIG_DIR=$B/cfg-native LEGATO_DEV_API_KEY=demo LEGATO_SNAPSHOT=$B/native.png LEGATO_SNAPSHOT_AFTER=13 \
  "$R/target/release/legato" native SINISTRES > $B/native.log 2>&1 &
N=$!
sleep 11
echo "scale $1: native window $(( $(ps -o rss= -p $N) / 1024 )) MB"
wait $N
before=$(pgrep -f com.apple.WebKit | sort)
env HOME=$B DKU_CONFIG_DIR=$B/cfg-go DKU_DEV_API_KEY=demo "$W/dku" flow SINISTRES > $B/go.log 2>&1 &
G=$!
sleep 11
web=0; for p in $(pgrep -f com.apple.WebKit | sort | comm -13 /dev/fd/3 - 3<<E
$before
E
); do r=$(ps -o rss= -p $p); web=$((web + ${r:-0})); done
echo "scale $1: Go window $(( $(ps -o rss= -p $G) / 1024 )) MB + WebKit $((web / 1024)) MB"
kill $G $D; sleep 1; kill -9 $G 2> /dev/null
