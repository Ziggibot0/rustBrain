import json

path = r"c:\Users\seakello\Desktop\rustBrain\logs\brain_20260409_042935.jsonl"
with open(path) as f:
    lines = f.readlines()

samples = [json.loads(l) for l in lines if '"event":"sample"' in l]

print(f"Total samples: {len(samples)}")
print()

# Show every 10th sample to see the full trajectory
print("=== FULL TRAJECTORY (every 5th sample) ===")
for i, s in enumerate(samples):
    if s["node_count"] == 0:
        continue
    if i % 5 == 0:
        fr = s["firing_rate"]
        th = s["threshold_floor"]
        noi = s["noise_amp"]
        inp = s["input_strength"]
        n = s["node_count"]
        e = s["total_edges"]
        mec = s["mean_edge_count"]
        ltp = s["ltp_events"]
        ltd = s["ltd_events"]
        act = s["active_count"]
        sp = s.get("sleep_pressure", 0)
        sleeping = s.get("sleeping", False)
        print(f't={s["tick"]:>7} n={n:>5} fr={fr:.4f} th={th:.4f} noi={noi:.4f} inp={inp:.4f} e={e:>6} mEC={mec:.1f} ltp={ltp:>4} ltd={ltd:>4} a={act:>4} sp={sp:.1f} {"ZZZ" if sleeping else ""}')

# Find peak firing rate
peak_fr = max(samples, key=lambda s: s["firing_rate"])
print(f"\nPeak firing rate: {peak_fr['firing_rate']:.4f} at tick {peak_fr['tick']}")

# Find where firing rate first exceeds 0.05
for s in samples:
    if s["firing_rate"] >= 0.05 and s["node_count"] > 0:
        print(f"First >5% firing: tick {s['tick']} fr={s['firing_rate']:.4f}")
        break

# Find where firing rate last exceeds 0.01
last_good = None
for s in samples:
    if s["firing_rate"] >= 0.01 and s["node_count"] > 10:
        last_good = s
if last_good:
    print(f"Last >1% firing: tick {last_good['tick']} fr={last_good['firing_rate']:.4f} th={last_good['threshold_floor']:.4f}")
