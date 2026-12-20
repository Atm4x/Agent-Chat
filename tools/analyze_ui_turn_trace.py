"""Summarize bounded Agent Chat native event-loop diagnostics (no input payloads)."""
import argparse
import csv
import math
from collections import defaultdict


def describe(ns):
    if not ns:
        return "n=0"
    values = sorted(x / 1e6 for x in ns)
    return f"n={len(values)} p50={values[(len(values)-1)//2]:.3f} p95={values[math.ceil(.95*len(values))-1]:.3f} max={values[-1]:.3f} ms"


def analyze(rows):
    starts = defaultdict(list)
    spans = defaultdict(list)
    wheels, scripted, paints, requests = [], [], [], []
    for ts, category, edge in rows:
        ts = int(ts)
        if edge == "begin":
            starts[category].append(ts)
            if category == "paint_host":
                paints.append(ts)
            if category == "wheel":
                wheels.append(ts)
            if category == "script_wheel":
                scripted.append(ts)
        elif edge == "end" and starts[category]:
            spans[category].append((starts[category].pop(), ts))
        elif edge == "mark" and category == "request_os":
            requests.append(ts)
    from bisect import bisect_left
    print("script wheel handler invocations:", len(scripted))
    within_wheel = [(a, requests[i]) for a,b in spans["wheel"]
                    if (i := bisect_left(requests, a)) < len(requests) and requests[i] <= b]
    print("wheel handler -> OS request inside same callback:", describe([b-a for a,b in within_wheel]))
    print("wheel inter-arrival:", describe([b-a for a,b in zip(wheels,wheels[1:])]))
    print("script wheel inter-arrival:", describe([b-a for a,b in zip(scripted,scripted[1:])]))
    print("paint inter-arrival:", describe([b-a for a,b in zip(paints,paints[1:])]))
    for name in sorted(spans):
        print(name + ":", describe([b-a for a,b in spans[name]]))
    for label, src, dst in [("wheel -> request", wheels, requests), ("wheel -> paint", wheels, paints),
                            ("script wheel -> request", scripted, requests), ("script wheel -> paint", scripted, paints),
                            ("request -> paint", requests, paints)]:
        paired = [(t, dst[i]) for t in src if (i := bisect_left(dst, t)) < len(dst)]
        print(label + " (next seen; not necessarily causal):", describe([b-a for a,b in paired]))
    for a,b in sorted(zip(paints,paints[1:]),key=lambda row: row[1]-row[0],reverse=True)[:12]:
        if b-a < 75_000_000:
            break
        inside = lambda values: bisect_left(values,b)-bisect_left(values,a)
        busy = sorted(((max(min(t_end,b)-max(t_start,a),0), label)
                       for label, items in spans.items() for t_start,t_end in items), reverse=True)[:3]
        print(f"long paint gap at +{a/1e9:.3f}s: {(b-a)/1e6:.2f}ms wheels={inside(wheels)} requests={inside(requests)}",
              ", ".join(f"{label}:{duration/1e6:.2f}ms" for duration,label in busy if duration))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trace")
    parser.add_argument("--start", type=float, default=0, help="first process-relative second")
    parser.add_argument("--end", type=float, default=float("inf"), help="last process-relative second")
    args = parser.parse_args()
    with open(args.trace, newline="", encoding="ascii") as trace:
        analyze(row for row in csv.reader(trace) if len(row) == 3 and row[0].isdigit()
                and args.start <= int(row[0]) / 1e9 < args.end)
