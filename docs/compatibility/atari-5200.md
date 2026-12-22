# Atari 5200 compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

Atari 5200 support is in development (M-A52). The desktop can start a cartridge,
but no game has been checked for a correct picture, sound or controls, and no
compatibility sweep has been run.

## What the desktop does today

- **BIOS.** The console needs the 2 KiB Atari 5200 BIOS, chosen in the BIOS folder or
  on the BIOS page. It is not included.
- **Starting a game.** A cartridge opens from the library or from Open game when its
  file ends in `.a52`, or when the cartridge system is set to Atari 5200. The
  cartridge type comes from your choice for the game, then the catalogue, then a
  `.car` header, then the size. When two types remain, the desktop asks once and
  remembers the answer for that game.
- **Controllers.** Each port takes a joystick (CX52), a Trak-Ball, a Wico analog
  stick, a Masterplay with a digital joystick, or nothing. The console can have four
  ports or two. The port devices apply when the game next starts.
  - A joystick follows the controller's stick, the directions, or the mouse. The
    second port can follow the first controller's right stick.
  - The stick has a dead zone and a calibration.
- **Keypad.** An on-screen keypad offers Start, Pause, Reset and the number keys, with
  the game's own names where the catalogue knows them, and a picture of your own if
  you choose one. The number row and the numeric keypad also type on port 1.
- **Settings.** Palette, artifact colors, borders and aspect ratio.

## Not yet covered

- The built-in open BIOS (issue #564).
- Benchmark scenario and compatibility sweep.

Owner-verified results: none recorded yet.
