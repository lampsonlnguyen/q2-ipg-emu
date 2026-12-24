# q2-ipg-emu: iPod Games for Q2 Pod

An emulator for iPod click-wheel games on the Shanling Q2 running [Q2 Pod](https://github.com/DiamondBond/q2-pod). It runs the original game program, so a game plays as it was made. You supply your own games. One original game, Brick Rally, comes with the app, so there is something to play straight away.

> **Status: works on a computer, untested on hardware.** Pac-Man and Ms. Pac-Man have been played through the whole app with sound and saves, and the Q2 build passes its tests on emulated MIPS. It has not run on a real Q2, so its speed there is unknown. For the other games it uses the settings [fliwheel](https://github.com/xXJSONDeruloXx/fliwheel) reached real play with in all 63 it tested; they have not been tried in this app.

## Install

1. Extract `q2-ipg-emu.zip` to the root of the microSD card (it makes a hidden `.ipg-emu` folder).
2. Copy your games into `.emuhub/ROMs/ipod/`, as `.ipg` files or game folders (the ones with `Executables` inside).
3. Open **Library → Games → iPod Games**.

**Only decrypted games run.** A copy straight from iTunes is locked with FairPlay; the list shows a padlock on it, says why when you press Centre, and leaves the file alone. A file that isn't a whole game shows "Can't be read". This project doesn't remove that lock or hold keys.

A picture beside a game with the same name (`PAC-MAN.jpg` or `.png` for `PAC-MAN.ipg`) is used as its cover. Without one, the artwork inside the `.ipg` is used, then a plain tile.

## Controls

| Q2 | In the list | In a game |
| --- | --- | --- |
| Click wheel | Browse | Click wheel |
| Centre | Play | Centre |
| Return | Leave | Menu |
| Previous / Next | Browse | Previous / Next |
| Play/Pause | | Play/Pause |
| Swipe | Browse | The button on that side |
| Tap the screen | Choose | Options |

**Hold Return and Centre together** for about a second to quit from anywhere; saves are written first.

Options, while playing:

- **Sound:** the game's (your music pauses and carries on when you leave), or your music. Needs Q2 Pod's `audio2`. If a game is silent, `Demo.ipg` (in the build's download) tells whether it is the game or the output: it plays a note every two seconds, and a higher one for Centre.
- **Picture:** original size, or filling the width.
- **Wheel:** *turn and click* for most games. *Touch* is for games that read where the finger rests on the wheel: a finger on the screen, or Play, Previous or Next held, then counts as touching that part of the wheel. Games known to need it start with it (Ms. Pac-Man, Bejeweled, Tetris, LOST, Phase, Bomberman, Lode Runner, CSI Miami). Return is Menu either way. Kept for each game.

Everything the app writes is in `.emuhub/q2-ipg-emu/`: `Saves/`, `Games/` (each game's wheel setting), `Covers/` and `Unpacked/` (both can be deleted; they are made again), and `q2-ipg-emu.log` with the run before beside it.

## Brick Rally

An original brick game for the click wheel, in the iPod's own program format (`homebrew/bricks.c`), so it runs through the same emulator as any other game. The wheel moves the bat (Previous and Next do too), Centre serves, Return or Play/Pause pauses. Twelve levels, then round again and faster. Some bricks drop a pill: **W** a wide bat, **+** another ball, **S** slower, **C** catches the ball (Centre lets it go), **1** a life. Grey bricks take two hits; dark ones don't break, though one gives way if the ball gets stuck among them. The best score, and the level you are on, are kept.

It lives in the app's own folder (`.ipg-emu/Games`), not among your games. A game of yours with the same name is shown instead of it.

## Speed

While a game runs, the log gets a frames-a-second line every 10 seconds (30 is full speed). From a shell on the Q2:

```sh
/mnt/mmc/.ipg-emu/q2-ipg-emu --bench "/mnt/mmc/.emuhub/ROMs/ipod/GAME.ipg" 20
```

It runs without a speed limit and prints frames and ARM instructions a second. Put `LITEWHEEL_JIT=0` in front to run without the recompiler: slower, and the way to tell whether a problem is the recompiler's.

## How it works

- `core/`: loads the game, runs its ARM code and stands in for the iPod's graphics, files and input. From [litewheel](https://github.com/JonaszPotoniec/litewheel) (commit `48736ed`), a fork of [fliwheel](https://github.com/xXJSONDeruloXx/fliwheel), which grew out of [clicky](https://github.com/daniel5151/clicky).
- `crates/a2m/`: the recompiler. It turns the game's ARM and Thumb code into MIPS32r2 code a block at a time, keeps ARM's registers in MIPS registers, works out flags only when something reads them, and jumps from block to block directly. What it leaves out goes to the interpreter.
- `vendor/armv4t_emu/`: the ARM interpreter (MIT), the recompiler's reference.
- `q2/`: the Q2 app: display, input, Cover Flow, sound, `.ipg` reader.
- `vendor/faad2/` (AAC) and `vendor/stb/` (pictures).
- `homebrew/`: original programs in the iPod's format: Brick Rally, and small ones for testing without a game.

Changes to the core for the Q2: shapes are filled along rows in whole numbers instead of with divisions for each pixel; game files are mapped from the card, not copied; textures a game deletes are freed; every sound has its volume, pitch and repeats, and can be stopped; a game is told it is being closed, so it saves. Also 32-bit atomics (MIPS32 has no 64-bit ones), memory claimed only as a game uses it (it filled 128 MB at the start, all the Q2 has), no outside crates, a screen drawn straight to the display no longer stays on its first frame, Thumb entry points, and the FairPlay, tracing and remote-control modules left out.

## Tests

- 1,500 random shapes, textures and blends drawn against a plain per-pixel renderer (`GL_SEEDS=20000` for more).
- Random ARM and Thumb programs run in the interpreter and, recompiled, in a small MIPS simulator; registers, flags, memory and instruction counts must match (`A2M_SEEDS=60000 cargo test --release -p a2m --features sim`).
- `homebrew/bricks-test.c` plays Brick Rally by itself through every level twice.
- CI runs the `homebrew/` programs on emulated MIPS with and without the recompiler; every picture must be the same.
- `tools/sound-test.py` runs the whole app with a stand-in for Q2 Pod's sound hand-over and records what reaches the headphone output. CI does it with the Q2 build and the Q2's own alsa-lib, and checks the Demo's notes.
- `Q2_SCREEN_FILE=out.ppm Q2_CARD_ROOT=DIR q2-ipg-emu` runs the whole app on a computer, taking input on its socket.

## Games
- [Download here](https://drive.google.com/drive/u/0/folders/1z4NV7TpBapqLZOeuMw_dIrMEJ_SHp7DJ)

## Build

```sh
cargo test --release --workspace      # on any computer
sh tools/build-q2.sh                  # dist/q2-ipg-emu.zip; needs the Q2 sysroot, see build.yml
```

## Licence

GPL-3.0-or-later ([LICENSE](LICENSE)), as litewheel. AAC decoding is [FAAD2](https://github.com/knik0/faad2) (GPL-2.0-or-later): code from FAAD2 is copyright (c) Nero AG, www.nero.com. Pictures are read with [stb_image](https://github.com/nothings/stb) (public domain). The interface font is DejaVu Sans Bold ([licence](q2/FONT-LICENSE)). Not affiliated with Apple or Shanling.
