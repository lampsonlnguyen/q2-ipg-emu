#!/usr/bin/env python3
"""Plays a game in the whole app with a stand-in for Q2 Pod and alsa-lib's own
library, and records what reaches the headphone output.
  sound-test.py GAME.ipg OUT.wav SECONDS [--keys "2.0:218 3:218"] [--saves DIR] [--drop S] -- COMMAND...
The stand-in answers /tmp/q2-ipg-emu.audio every 500 ms as the firmware does.
--drop S takes the output away S seconds after the sound began, for a second.
`plughw:0,0` is a file plugin writing to a pipe that is read at 44.1 kHz."""
import os, shutil, socket, subprocess, sys, tempfile, threading, time, wave

a = sys.argv[1:]; cut = a.index('--'); cmd, a = a[cut + 1:], a[:cut]
opt = {a[i][2:]: a[i + 1] for i in range(3, len(a), 2)}
game, out, seconds = a[0], a[1], float(a[2])
keys = [(float(t), int(k)) for t, k in (x.split(':') for x in opt.get('keys', '').split())]
root = tempfile.mkdtemp(); card = root + '/card'; roms = card + '/.emuhub/ROMs/ipod'
os.makedirs(roms); shutil.copy(game, roms)
# the list opens at the game played last: not at the one that comes with the app
os.makedirs(card + '/.emuhub/q2-ipg-emu'); open(card + '/.emuhub/q2-ipg-emu/last', 'w').write(os.path.splitext(os.path.basename(game))[0])
if opt.get('saves'): shutil.copytree(opt['saves'], card + '/.emuhub/q2-ipg-emu/Saves')
fifo = root + '/pcm'; os.mkfifo(fifo)
with open(root + '/asound.conf', 'w') as f:
    f.write('pcm.plughw { @args [ CARD DEV ] @args.CARD { type string } @args.DEV { type string } type plug slave.pcm "sink" }\n'
            'pcm.sink { type file slave.pcm { type null } file "%s" format raw }\n' % fifo)
request, sound = '/tmp/q2-ipg-emu.audio', []
for f in (request, '/tmp/q2-ipg-emu.input.sock'):
    if os.path.lexists(f): os.unlink(f)
open('/tmp/q2-addon.caps', 'w').write('game audio audio2 gameview\n')
done, first, asked = threading.Event(), [None], []

def firmware():
    while not done.wait(.5):
        try: text = open(request).read().strip()
        except OSError: continue
        if text in ('game', 'music'): asked.append(text)
        if text == 'game':
            time.sleep(.15); open(request + '.tmp', 'w').write('plughw:0,0\n'); os.rename(request + '.tmp', request)
        elif text == 'music': os.unlink(request)

def speaker():
    drop = float(opt.get('drop', 'inf'))
    while not done.is_set():
        with open(fifo, 'rb', buffering=0) as f:
            began, got = time.time(), 0
            if first[0] is None: first[0] = began
            while not done.is_set():
                data = f.read(2048)
                if not data: break
                sound.append(data); got += len(data)
                time.sleep(max(0, began + got / 176400 - time.time()))
                if time.time() - first[0] > drop: drop = float('inf'); break
        time.sleep(1)
def total(): return sum(map(len, sound))

for t in (firmware, speaker): threading.Thread(target=t, daemon=True).start()
p = subprocess.Popen(cmd, env=dict(os.environ, Q2_CARD_ROOT=card, Q2_SCREEN_FILE=root + '/screen.ppm', ALSA_CONFIG_PATH=root + '/asound.conf'))
start = time.time(); s = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
def send(m): s.sendto(m.encode(), '/tmp/q2-ipg-emu.input.sock')
for t, k in keys:
    time.sleep(max(0, start + t - time.time())); send(f'k d {k}'); time.sleep(.12); send(f'k u {k}')
time.sleep(max(0, start + seconds - time.time()))
p.terminate(); code = p.wait(15); time.sleep(.7); done.set()
with wave.open(out, 'wb') as w: w.setparams((2, 2, 44100, 0, 'NONE', '')); w.writeframes(b''.join(sound))
print(open(card + '/.emuhub/q2-ipg-emu/q2-ipg-emu.log').read()[-1500:])
print(f'exit {code}; asked {asked}; sound began {first[0] - start if first[0] else None} s after the start, {total() / 176400:.1f} s recorded')
shutil.rmtree(root)
