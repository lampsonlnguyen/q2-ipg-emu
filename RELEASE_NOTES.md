**Tested in the real Q2 Pod firmware (2.1.3) in the Q2 emulator;** reports from a real Q2 are welcome.

An emulator for iPod click-wheel games on the Shanling Q2 with Q2 Pod. It runs your own decrypted `.ipg` games; none are included.

**New since 0.4.0-beta.2: controls that match Q2 Pod**
- **Wheel in games:** the travel of one Q2 Pod row is one step in a game's menu, at your Wheel Sensitivity. Before, it ran faster and ignored the setting.
- **Sensitivity** in the options, 50 to 200%, kept for each game.
- **Swipes** in a game are one press each, however long.
- **Covers** follow the finger, and a flick glides on. Small movements no longer count as a tap.
- **Buttons** that brush the wheel don't turn it.
- **Long lists** speed up in a long spin, and go round after a pause at the end.

**New since 0.3**
- **Faster:** a frame of Pac-Man takes about 40% less work.
- **Crashes:** details go to the log, and the next start of that game offers a slower safe mode. Options has it too.
- **Unpacking** shows its progress, can be cancelled with Return, and says when the card is full.
- **The list** stays smooth while covers load, and side covers have clean edges. Options are on a panel, easier to read.
- **33 languages:** the app follows Q2 Pod's.
- Memory is given back after each game. Unpacked copies of games you removed are cleared.

**Install**
1. Unzip `q2-ipg-emu.zip` to the top of the microSD card (it holds a hidden `.ipg-emu` folder).
2. Copy your `.ipg` games, and `Demo.ipg` from below, into `.emuhub/ROMs/ipod/`.
3. Open **Library → Games → iPod Games**. If a game is silent, the Demo tells whether sound works at all: a note every two seconds, a higher one for Centre.

Tap the screen for options. Hold Return and Centre together to quit; the game is saved first.

**What has been tested**
- Pac-Man 1.0 and Ms. Pac-Man, in the emulated firmware: menus, mazes, sound, saves, and several runs of random input.
- Other games are untried in this app. They use the per-game settings that the fliwheel project reports playing 63 iPod games with. Expect some to need fixes.
- Games still locked with FairPlay don't run.

**Reporting a problem:** please attach `.emuhub/q2-ipg-emu/q2-ipg-emu.log` and `q2-ipg-emu-previous.log` from the card, and name the game. They show the frame rate (30 is full speed) and any errors.
