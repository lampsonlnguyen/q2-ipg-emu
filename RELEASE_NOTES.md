**Beta: not yet run on a real Q2.** It passes its tests on a computer and on emulated MIPS with the Q2's own sound library. Its speed on the Q2 is unknown.

An emulator for iPod click-wheel games on the Shanling Q2 with Q2 Pod. It runs your own decrypted `.ipg` games; none are included.

**New in this beta**
- **Locked games** show a padlock in the list, and Centre says why they don't open. Files that aren't a whole game show "Can't be read".

**Install**
1. Unzip `q2-ipg-emu.zip` to the top of the microSD card (it holds a hidden `.ipg-emu` folder).
2. Copy your `.ipg` games, and `Demo.ipg` from below, into `.emuhub/ROMs/ipod/`.
3. Open **Library → Games → iPod Games**. If a game is silent, the Demo tells whether sound works at all: a note every two seconds, a higher one for Centre.

Tap the screen for options. Hold Return and Centre together to quit; the game is saved first.

**What has been tested**
- Pac-Man 1.0 and Ms. Pac-Man were played on a computer: menus, mazes, sound, saves and resume.
- Other games are untried in this app. They use the per-game settings that the fliwheel project reports playing 63 iPod games with. Expect some to need fixes.
- Games still locked with FairPlay don't run.

**Reporting a problem:** please attach `.emuhub/q2-ipg-emu/q2-ipg-emu.log` from the card, and name the game. The log shows the frame rate (30 is full speed) and any errors.
