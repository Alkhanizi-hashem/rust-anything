#!/usr/bin/env python3
"""Per-section tally of a resume log for the current binary id (last line of a case wins)."""
import sys, collections
log, rid = sys.argv[1], sys.argv[2]
last = {}
for l in open(log):
    f = l.rstrip("\n").split("\t")
    if len(f) == 4 and f[0] == rid:
        last[f[1]] = (f[2], f[3])
per = collections.defaultdict(collections.Counter)
for sec, kind in last.values():
    per[sec][kind] += 1
tot = collections.Counter()
for sec in sorted(per):
    print("%-26s %s" % (sec, dict(per[sec])))
    tot.update(per[sec])
print("TOTAL", sum(tot.values()), dict(tot))
