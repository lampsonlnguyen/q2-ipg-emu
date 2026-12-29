# q2-ipg-emu: iPod Games for Q2 Pod

An emulator for iPod click-wheel games on the Shanling Q2 running [Q2 Pod](https://github.com/DiamondBond/q2-pod). It runs the original game program, so a game plays as it was made. You supply your own games; none are included.

> **Status: works in the real Q2 Pod firmware in the [Q2 emulator](https://github.com/lampsonlnguyen/q2-emulation); not yet run on a real Q2.** There the app opens from the Games list, plays Pac-Man and Ms. Pac-Man at full speed with sound, saves and hands the sound back. For the other games it uses the settings [fliwheel](https://github.com/xXJSONDeruloXx/fliwheel) reached real play with in all 63 it tested; they have not been tried in this app.

## Install

1. Extract `q2-ipg-emu.zip` to the root of the microSD card (it makes a hidden `.ipg-emu` folder).
2. Copy your games into `.emuhub/ROMs/ipod/`, as `.ipg` files or game folders (the ones with `Executables` inside).
3. Open **Library → Games → iPod Games**.

**Only decrypted games run.** A copy straight from iTunes is locked with FairPlay; the list shows a padlock on it, says why when you press Centre, and leaves the file alone. A file that isn't a whole game shows "Can't be read". This project doesn't remove that lock or hold keys.

The first start of an `.ipg` unpacks it, with a progress bar; Return cancels. It needs the game's size in free space, and is removed again once the `.ipg` is gone from the card.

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
- **Speed:** *fast*, or *safe mode*, which leaves the recompiler out. Much slower; for a game that crashes. Kept for each game.

If a game takes the app down, the next start of it says so and offers safe mode. What happened is in the log.

The wheel, the screen and the buttons follow Q2 Pod's own rules, at its **Wheel Sensitivity**:

- **Lists:** a row takes the wheel travel it takes in Q2 Pod's menus. Lists of more than 16 games gather speed in a long spin. At an end, a step after a pause goes round.
- **Games:** the travel of one Q2 Pod row is one step in a game's menu (8 of the iPod wheel's 96 detents), so a turn goes 60% as far as on an iPod at the default sensitivity. **Sensitivity** in the options changes that for one game, 50 to 200%.
- **Screen:** covers follow the finger, 90 pixels each, and a flick goes on. In a game a swipe is one press however long, from 60 pixels. A touch that moves more than 10 pixels is not a tap.
- A button press that brushes the wheel doesn't turn it.

The app shows the language Q2 Pod is set to (33 so far, in [`lang/`](lang/); others are in English).

Everything the app writes is in `.emuhub/q2-ipg-emu/`: `Saves/`, `Games/` (each game's wheel, sensitivity and speed), `Covers/` and `Unpacked/` (both can be deleted; they are made again), and `q2-ipg-emu.log` with the run before beside it.

## Speed

While a game runs, the log gets a frames-a-second line every 10 seconds (30 is full speed), with the longest wait for a frame and the memory in use. From a shell on the Q2:

```sh
/mnt/mmc/.ipg-emu/q2-ipg-emu --bench "/mnt/mmc/.emuhub/ROMs/ipod/GAME.ipg" 20
```

It runs without a speed limit and prints frames and ARM instructions a second. Put `LITEWHEEL_JIT=0` in front to run without the recompiler: slower, and the way to tell whether a problem is the recompiler's.

Pac-Man takes about 6 million MIPS instructions a frame, some 180 million a second, to run and draw (counted in the Q2 emulator); each core of a Q2 does about a billion.

In the Q2 emulator games run interpreted, and slowly: it gives an app 160 MB of addresses, too few for the recompiler. A Q2 gives 2 GB.

## How it works

- `core/`: loads the game, runs its ARM code and stands in for the iPod's graphics, files and input. From [litewheel](https://github.com/JonaszPotoniec/litewheel) (commit `48736ed`), a fork of [fliwheel](https://github.com/xXJSONDeruloXx/fliwheel), which grew out of [clicky](https://github.com/daniel5151/clicky).
- `crates/a2m/`: the recompiler. It turns the game's ARM and Thumb code into MIPS32r2 code a block at a time, keeps ARM's registers in MIPS registers, works out flags only when something reads them, and jumps from block to block directly. What it leaves out goes to the interpreter.
- `vendor/armv4t_emu/`: the ARM interpreter (MIT), the recompiler's reference.
- `q2/`: the Q2 app: display, input, Cover Flow, sound, `.ipg` reader.
- `vendor/faad2/` (AAC) and `vendor/stb/` (pictures).
- `homebrew/`: small original programs in the iPod's format, for testing without a game.

Changes to the core for the Q2: the picture is made of whole 32-bit pixels, sprites are filled as rectangles and everything else along rows in whole numbers, instead of with divisions for each pixel; game files are mapped from the card, not copied; textures a game deletes are freed; every sound has its volume, pitch and repeats, and can be stopped; a game is told it is being closed, so it saves. Also 32-bit atomics (MIPS32 has no 64-bit ones), memory claimed only as a game uses it (it filled 128 MB at the start, all the Q2 has), no outside crates, a screen drawn straight to the display no longer stays on its first frame, Thumb entry points, and the FairPlay, tracing and remote-control modules left out.

## Tests

- 1,500 random shapes, textures and blends drawn against a plain per-pixel renderer (`GL_SEEDS=20000` for more).
- Random ARM and Thumb programs run in the interpreter and, recompiled, in a small MIPS simulator; registers, flags, memory and instruction counts must match (`A2M_SEEDS=60000 cargo test --release -p a2m --features sim`).
- `tools/firmware-test.mjs` opens the app from Library → Games in the real firmware, plays with random input and leaves again. CI does it with the Demo.
- `--trace GAME FRAMES - SCRIPT` plays a game by a script, the same each time, and prints a checksum of every picture. 2,500 frames each of Pac-Man and Ms. Pac-Man, mazes included, are the same recompiled and interpreted.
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

## Release

1. Write what is new in `RELEASE_NOTES.md`.
2. Change [`VERSION`](VERSION) and push both to `main`.

When the build and tests pass, GitHub tags that version and publishes it with `q2-ipg-emu.zip` and `Demo.ipg`. A beta (`0.5.0-beta.1`) is a full release too, not a pre-release. Pushes that leave `VERSION` alone publish nothing.

## Licence

GPL-3.0-or-later ([LICENSE](LICENSE)), as litewheel. AAC decoding is [FAAD2](https://github.com/knik0/faad2) (GPL-2.0-or-later): code from FAAD2 is copyright (c) Nero AG, www.nero.com. Pictures are read with [stb_image](https://github.com/nothings/stb) (public domain). The interface font is DejaVu Sans Bold ([licence](q2/FONT-LICENSE)); the letters in `lang/*.q2l` are drawn from Liberation Sans Bold and Noto Sans CJK Bold (SIL Open Font License 1.1), Loma Bold (TLWG, GPL with font exception) and DejaVu Sans Bold. Not affiliated with Apple or Shanling.
