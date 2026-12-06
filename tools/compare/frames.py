#!/usr/bin/env python3
# frames.py OUT.tsv FROM TO: what the frames of LEGATO_FRAMES cost between two
# instants (seconds since the start). Each line holds the cost of the frame
# before it, so the columns are read one line late.
import sys

f, a, b = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
rows = [list(map(float, l.split())) for l in open(f) if l.strip()]
w = [(rows[i][1], rows[i + 1][2], rows[i + 1][3]) for i in range(len(rows) - 1) if a <= rows[i][0] < b]
if not w:
    sys.exit(f"{f}: no frame between {a} and {b} s")


def q(v, p):
    v = sorted(v)
    return v[min(len(v) - 1, int(p * len(v)))]


dt, cpu, gpu = (list(c) for c in zip(*w))
print(f"{len(w)} frames, {len(w) / (b - a):.1f}/s | interval p50 {q(dt, .5):.1f} p95 {q(dt, .95):.1f} max {max(dt):.1f} ms, "
      f"{sum(d > 20 for d in dt)} past 20 ms | cpu p50 {q(cpu, .5):.1f} p95 {q(cpu, .95):.1f} max {max(cpu):.1f} ms | "
      f"gpu p50 {q(gpu, .5):.1f} p95 {q(gpu, .95):.1f} ms")
