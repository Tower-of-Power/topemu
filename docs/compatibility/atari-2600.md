# Atari 2600 compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

Atari 2600 support is in development (M-A26). The desktop can start a cartridge,
but no game has been checked for a correct picture, sound or controls, and no
compatibility sweep has been run.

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
- Cheats, headless launch and the benchmark scenario (issue #381, part 2).
- The Supercharger and its tape (issue #387), the DPC chip (issue #385) and ARM
  cartridges (issue #420).
- Keypad keys are fixed: the number row and the numeric keypad.

Owner-verified results: none recorded yet.
