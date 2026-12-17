import json, sys

path = r"c:\Users\seakello\Desktop\rustBrain\logs\brain_20260409_042935.jsonl"
with open(path) as f:
    lines = f.readlines()

samples = [json.loads(l) for l in lines if '"event":"sample"' in l]

# First 30 samples with nodes
print("=== EARLY (first 30 with nodes) ===")
count = 0
for s in samples:
    if s["node_count"] > 0:
        print(f't={s["tick"]:>6} n={s["node_count"]:>5} fr={s["firing_rate"]:.4f} th={s["threshold_floor"]:.4f} noi={s["noise_amp"]:.4f} inp={s["input_strength"]:.4f} e={s["total_edges"]:>6} mEC={s["mean_edge_count"]:.1f} ltp={s["ltp_events"]:>4} ltd={s["ltd_events"]:>4} a={s["active_count"]:>4}')
        count += 1
        if count >= 30:
            break

# Last 10
print("\n=== LAST 10 ===")
for s in samples[-10:]:
    print(f't={s["tick"]:>6} n={s["node_count"]:>5} fr={s["firing_rate"]:.4f} th={s["threshold_floor"]:.4f} noi={s["noise_amp"]:.4f} inp={s["input_strength"]:.4f} e={s["total_edges"]:>6} mEC={s["mean_edge_count"]:.1f} ltp={s["ltp_events"]:>4} ltd={s["ltd_events"]:>4} a={s["active_count"]:>4}')

# Find the moment threshold first hits 1.0
print("\n=== THRESHOLD TRANSITION ===")
prev_th = 0
for s in samples:
    if s["node_count"] > 0:
        th = s["threshold_floor"]
        if th >= 0.9 and prev_th < 0.9:
            # Print 5 before and after
            idx = samples.index(s)
            for ss in samples[max(0,idx-5):idx+5]:
                print(f't={ss["tick"]:>6} n={ss["node_count"]:>5} fr={ss["firing_rate"]:.4f} th={ss["threshold_floor"]:.4f} noi={ss["noise_amp"]:.4f} inp={ss["input_strength"]:.4f} e={ss["total_edges"]:>6} ltp={ss["ltp_events"]:>4} ltd={ss["ltd_events"]:>4}')
            break
        prev_th = th
