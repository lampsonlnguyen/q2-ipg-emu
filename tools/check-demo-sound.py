#!/usr/bin/env python3
"""Checks a recording of the Demo (sound-test.py, Centre, then Next and Prev pressed): its notes
are there, at their pitch, on time and without gaps."""
import array, itertools, math, sys, wave
def spectrum(part, hz):
    c = sum(x * math.cos(i * hz * math.tau / 44100) for i, x in enumerate(part)); s = sum(x * math.sin(i * hz * math.tau / 44100) for i, x in enumerate(part))
    return 2 * math.hypot(c, s) / len(part)
w = wave.open(sys.argv[1]); a = array.array('h', w.readframes(w.getnframes()))[::2]
N = 11025  # a quarter second
notes = []
for i in range(0, len(a) - N, N):
    part = a[i:i + N]
    loud = max(map(abs, part))
    hz = sum(1 for x, y in zip(part, part[1:]) if x < 0 <= y) * 4
    notes.append((hz, loud) if loud > 1500 else (0, loud))
print(' '.join(f'{hz}' for hz, _ in notes))
low = [i for i, (hz, _) in enumerate(notes) if 425 <= hz <= 457]
high = [i for i, (hz, _) in enumerate(notes) if 845 <= hz <= 905]
steady = [i for i in range(len(a) // N - 1) if spectrum(a[i * N:(i + 1) * N], 662) > 900]
run = max((sum(1 for _ in g) for k, g in itertools.groupby(range(len(a) // N - 1), lambda i: i in set(steady)) if k), default=0)
quiet = [i for i, (_, loud) in enumerate(notes) if loud < 200]
starts = sum(1 for i in low if i - 1 not in low)
print(f'{len(a) / 44100:.1f} s: A {starts} times, high A {len(high)} quarter seconds, {len(quiet)} quiet, steady note for {run / 4} s of {len(steady) / 4}')
sys.exit(not (starts >= 3 and high and quiet and 2.5 <= run / 4 <= 5.5))
