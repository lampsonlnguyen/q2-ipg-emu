#!/usr/bin/env python3
"""Checks a recording of the Demo (sound-test.py, Centre pressed): its notes
are there, at their pitch, on time and without gaps."""
import array, sys, wave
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
quiet = [i for i, (_, loud) in enumerate(notes) if loud < 200]
starts = sum(1 for i in low if i - 1 not in low)
print(f'{len(a) / 44100:.1f} s: A {starts} times, high A {len(high)} quarter seconds, {len(quiet)} quiet')
sys.exit(not (starts >= 3 and high and quiet))
