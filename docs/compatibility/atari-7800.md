# Atari 7800 compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

Atari 7800 support is in development (M-A78). The desktop can start a cartridge,
but no game has been checked for a correct picture, sound or controls, and no
compatibility sweep has been run.

## What the desktop does today

- **Starting a game.** A cartridge opens from the library or File → Start when its file
  has a 7800 header, ends in `.a78`, or is set to Atari 7800 in the game's Cartridge
  settings. A file with weak evidence asks which system it belongs to.
- **Console BIOS.** The NTSC and PAL consoles each need their own BIOS, chosen on the
  BIOS page. A missing, wrong or ambiguous BIOS is refused with the reason.
- **Signature.** The console BIOS checks the cartridge as the hardware does. When it
  refuses one and switches to Atari 2600 mode, the app says so. Only the NTSC BIOS
  checks a signature.
- **Cartridge board.** The board comes from your choice in the Cartridge section, the
  file's header, or the cartridge database. When nothing names it, or the header and the
  database disagree, a dialog asks and the choice is kept for the game. The sound chip
  (POKEY) can be chosen in the same section.
- **High Score Cartridge.** It sits under the game when the file or the cartridge
  database says so, or when the settings turn it on. It needs its own ROM on the BIOS
  page. Every game shares one score store per TV standard.
- **Console switches.** Power, Reset, Select, Pause and the two difficulty switches are
  on a bar under the picture, in a Console menu and on hotkeys. The 7800 has no soft
  reset: Power turns the console off and on. Either pad's Start, Select and X work Pause,
  Select and Reset, except on a SNES2Atari adapter, which keeps them.
- **Controllers.** Each jack takes a ProLine pad, an Atari joystick, paddles (moved by
  the mouse or keys), the XG-1 light gun (aimed with the mouse), a driving controller, a
  keypad (keys 1–9, 0, `[` for `*`, `]` for `#`), a Trak-Ball, an Atari ST or Amiga
  mouse or a SNES pad on a SNES2Atari adapter, or stays empty. The right jack also
  takes a SaveKey or AtariVox, which saves to one store per TV standard; its speech is
  not reproduced. A change applies at once, and movies and save states keep it. A SaveKey
  or AtariVox chosen for a game that started without one applies the next time it starts.
  With two controllers that the mouse moves, it drives the left one.
- **Settings.** TV standard, the jacks, the difficulty switches at power-on, run-ahead,
  the palette, artifact colors on NTSC (an approximation, U-1819), the visible picture and
  the shader.

## Not yet covered

- AtariVox speech.
- Cheats and achievements.

Owner-verified results: none recorded yet.
