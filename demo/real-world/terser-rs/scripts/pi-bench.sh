#!/bin/sh
# scripts/pi-bench.sh <terser-rs binary> <terser clone with node_modules and dist/> <input.js>...
# On the Raspberry Pi 4: runs Node's Terser and the Rust binary on each input with `-c -m`, five
# times each, and prints best time, peak RSS and whether the two outputs are byte-identical.
# Before measuring: performance governor, SSD instead of the SD card, a fan, and discard any run
# where `vcgencmd get_throttled` is not 0x0.
set -eu
rust=$1; clone=$2; shift 2
command -v /usr/bin/time >/dev/null || { echo "needs /usr/bin/time (apt install time)"; exit 1; }
echo "node $(node -v)  terser $(node -p "require('$clone/package.json').version")  $(uname -m)"
throttled() { command -v vcgencmd >/dev/null && vcgencmd get_throttled || true; }
best() { # best <label> <cmd...> reading stdin file $in
  label=$1; shift; b=999999; mem=0
  for i in 1 2 3 4 5; do
    /usr/bin/time -f '%e %M' -o /tmp/pi-time "$@" < "$in" > /tmp/pi-out-$label
    t=$(cut -d' ' -f1 /tmp/pi-time); m=$(cut -d' ' -f2 /tmp/pi-time)
    b=$(echo "$t $b" | awk '{print ($1<$2)?$1:$2}'); mem=$m
  done
  echo "$b $((mem/1024))"
}
for in in "$@"; do
  echo "== $in ($(wc -c < "$in") bytes)  $(throttled)"
  n=$(best node node "$clone/bin/terser" -c -m)
  r=$(best rust "$rust" -c -m)
  if cmp -s /tmp/pi-out-node /tmp/pi-out-rust; then same=identical; else same=DIFFERENT; fi
  echo "node: $n (s, MB)   rust: $r (s, MB)   output: $same   $(throttled)"
done
du -sh "$rust"
