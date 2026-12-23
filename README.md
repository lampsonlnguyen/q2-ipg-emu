# q2-ipg-emu: iPod Games for Q2 Pod

An emulator for iPod click-wheel games on the Shanling Q2 running [Q2 Pod](https://github.com/DiamondBond/q2-pod). It runs the original game program, so a game plays as it was made. You supply your own games; none are included.

> **Status: first build.** It has not run on a real Q2 and has not been tried with a commercial game yet. There is no sound yet. Speed on the Q2 is unknown: see [Speed test](#speed-test).

## Install

1. Extract `q2-ipg-emu.zip` to the root of the microSD card (it makes a hidden `.ipg-emu` folder).
2. Copy your games into `.emuhub/ROMs/ipod/`, as `.ipg` files or game folders (the ones with `Executables` inside).
3. Open **Library → Games → iPod Games**.

**Only decrypted games run.** A copy straight from iTunes is locked with FairPlay; the app says so and leaves it alone. This project doesn't remove that lock or hold keys.

## Controls

| Q2 | iPod |
| --- | --- |
| Click wheel | Click wheel |
| Centre | Centre |
| Return | Menu |
| Previous / Next | Previous / Next |
| Play/Pause | Play/Pause |
| Swipe | The button on that side of the wheel |
| Tap the screen | Resume, picture size, save and leave |

Holding Return quits, as in every Q2 Pod game; saves are written first.

Saves are in `.emuhub/q2-ipg-emu/Saves/`, unpacked `.ipg` files in `.emuhub/q2-ipg-emu/Unpacked/`. The log of each run is `.emuhub/q2-ipg-emu/q2-ipg-emu.log`, with the run before beside it.

## Speed test

While a game runs, the log gets a frames-a-second line every 10 seconds (30 is full speed). From a shell on the Q2:

```sh
/mnt/mmc/.ipg-emu/q2-ipg-emu --bench "/mnt/mmc/.emuhub/ROMs/ipod/GAME.ipg" 20
```

It runs without a speed limit and prints frames and ARM instructions a second, and peak memory.

## How it works

- `core/`: loads the game, runs its ARM code and stands in for the iPod's graphics, files and input. From [litewheel](https://github.com/JonaszPotoniec/litewheel) (commit `48736ed`), a fork of [fliwheel](https://github.com/xXJSONDeruloXx/fliwheel), which grew out of [clicky](https://github.com/daniel5151/clicky).
- `vendor/armv4t_emu/`: the ARM interpreter (MIT).
- `q2/`: the Q2 app: display, input, game list, `.ipg` reader.
- `homebrew/`: a small original test program in the iPod's format, for testing without a game.

Changes to the core for the Q2: 32-bit atomics (MIPS32 has no 64-bit ones), memory claimed only as a game uses it (it filled 128 MB at the start, all the Q2 has), no outside crates, and the FairPlay, tracing and remote-control modules left out.

## Build

```sh
cargo test --release --workspace      # on any computer
sh tools/build-q2.sh                  # dist/q2-ipg-emu.zip; needs the Q2 sysroot, see build.yml
```

## Licence

GPL-3.0-or-later ([LICENSE](LICENSE)), as litewheel. The interface font is DejaVu Sans Bold ([licence](q2/FONT-LICENSE)). Not affiliated with Apple or Shanling.
