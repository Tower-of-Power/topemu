# Atari 2600 compatibility

[Compatibility index and legend](README.md)

Automated comparison: 563 files, builds `68d8fca33` and `db6b0ec24`, next to the Stella
libretro core (`66765f91`).

The records of 551 of these dumps, with captures, are in the
[`games` repository](https://github.com/Tower-of-Power/games/blob/main/compat/a2600.json).

| Result | Files |
| --- | ---: |
| Same picture as the reference (up to 0.2% of the pixels differ) | 531 |
| Almost the same (0.2% to 0.9% of the pixels differ) | 18 |
| Different, with a known cause | 12 |
| Light-gun aim too high (Sentinel, U-6600) | 1 |
| Not a cartridge (audio tapes) | 1 |

Both emulators get the same controller input, and a script compares the picture, the RAM
and the sound at the title, at the start and at three points of the play. This is a short
automated run. It does **not** mean that a game was played to the end.

- **Difficulty switches.** The comparison sets both switches to B on the two sides. Only
  Morse Code Tutor ran with both at A.
- **Known gaps.** Smurfs Save the Day needs the Kid Vid tape recorder, which is not
  modelled
  ([games#65](https://github.com/Tower-of-Power/games/issues/65)). The light-gun shots of
  Sentinel land above the aim
  ([games#64](https://github.com/Tower-of-Power/games/issues/64)).
- **Play not confirmed.** Artillery Duel, Berenstain Bears, Fireball, Space Shuttle and
  World End did not answer the test input, and Secret Quest did not leave its title
  screen. Their picture is the same as the reference.
- **Speed.** On an Intel N100, with build `752e31494`, 99% of the fields of each of the
  559 measured games took less than 8 ms. The limit is 16.7 ms at 60 Hz and 20 ms at
  50 Hz. In 22 games, 1 to 14 of the 3,600 fields went above the limit. In two more runs,
  18 of these games had no such field, and the other four had them in only one of the two
  runs. The load of the computer is the probable cause.

## What the desktop does today

- **Starting a game.** A cartridge opens from the library or File → Start when the
  catalogue knows it, when its file ends in `.a26`, or when the cartridge system is set
  to Atari 2600 in the game's Cartridge settings. Size alone never chooses the system,
  because the Atari 5200 and 7800 use the same sizes and `.bin`.
- **Cartridge scheme.** The scheme is chosen from, in order: your choice in the game's
  Cartridge settings, the catalogue, a scheme suffix in the file name, and the image
  itself. A scheme that does not fit the image is refused with the reason before the
  running game is touched.
- **Console switches.** Power, Game Reset, Select, TV Type (Color / B&W) and the two
  difficulty switches are on a bar under the picture, in a Console menu and on hotkeys.
  The bar shows the switches as the machine reads them.
- **Controllers.** Each jack takes a joystick, paddles, a driving controller, a keypad,
  a Booster Grip, a Mega Drive pad, a Joystick 2B+, a Trak-Ball, an Atari mouse, an
  Amiga mouse, a MindLink, an XG-1 light gun or the CompuMate keyboard, which fills both
  jacks. The right jack also takes a SaveKey or an AtariVox. A change applies at once,
  with no restart, and a movie records it.
  - The mouse moves a Trak-Ball or a mouse, with the direction keys as a fallback, and
    its buttons press the button. The mouse also moves a MindLink sensor, and Left and
    Right do the same.
  - The mouse aims the XG-1 over the picture, and its left button or fire pulls the
    trigger.
  - The CompuMate types from the captured keyboard (Ctrl+Alt+Esc releases it): letters,
    digits, Enter, Space, `<` and `>` (also `[` and `]`), with Ctrl as Function and
    Shift as Shift.
- **Settings.** TV standard (Auto uses the catalogue), palette, visible window,
  phosphor persistence, aspect ratio, run-ahead and the power-on state.

## Not yet covered

- A fixed-refresh vsync window for the 60 Hz and 50 Hz modes: the desktop paces by
  the timer (ADR-0020, "Output and pacing").
- The Kid Vid tape recorder.
- Keypad keys are fixed: the number row and the numeric keypad.

Owner-verified results: none recorded yet.
