<!-- SPDX-License-Identifier: MPL-2.0 -->
# Mattel Intellivision compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The desktop starts Intellivision cartridges and plays them with the disc, the
side buttons and the keypad of both hand controllers. No retail game has been run:
the console's ROM images were not available to this project, so the launch is
proven with test programs in the session and with the refusals below.

## What starts

- **Library and File → Open.** Cartridges appear under the **Intellivision**
  (`INTV`) sidebar row. `.int` and `.itv` files are recognised by name. A
  `.bin` or `.rom` file is recognised when it is an Intellicart container, or a
  known image of up to 32 KiB. Another one opens after **Intellivision** is
  chosen as its system.
- **Memory map.** A plain image does not say where its parts go. The map comes
  from a `.cfg` file with the same name in the same folder, or from the table of
  known images. Any other image gets the most common map, and the status of the
  game says so. The `.cfg` file is not read from inside an archive.
- **Console.** **Intellivision**, **Sears Super Video Arcade** or
  **Intellivision II**, read when the game starts.
- **Controls.** The first player has the left hand controller and the second
  player the right one. They cannot be changed in the settings yet: the pages
  come with a later step of
  [ADR-0065](../adr/0065-controls-pointers-and-vibration.md).

  | Hand controller | Controller | Keys, player 1 | Keys, player 2 |
  | --- | --- | --- | --- |
  | Disc | left stick (16 directions) or D-pad (8) | arrows | I J K L |
  | Top buttons | left face button | A | N |
  | Bottom left button | bottom face button | S | M |
  | Bottom right button | right face button | D | full stop |

- **Keypad.** Keyboard keys only. The keypad on the screen, keys on a controller
  and a page to change them come with later steps of
  [ADR-0067](../adr/0067-keypads-and-keyboards.md).

  | Keypad | Player 1 | Player 2 |
  | --- | --- | --- |
  | 0 to 9 | number row | numeric keypad |
  | Clear | `[` | numeric `.` |
  | Enter | `]` | numeric Enter |

  These are places on a US keyboard. Two keys of player 2, the full
  stop (bottom right button) and the numeric `.` (Clear), are also the shortcut
  that advances one frame. Change that shortcut in the settings when
  the second player uses the keyboard.

## ROM images

Two are required, and there is no replacement: the Executive of the chosen
console and the graphics ROM. Choose them in **Settings → BIOS**, or put them
in the BIOS folder under any name. A launch without them is refused and names
each missing image.

| Slot | Console | Bytes | SHA-1 |
| --- | --- | --- | --- |
| `intv-exec` | Intellivision | 8,192 | `5a65b922b562cb1f57dab51b73151283f0e20c7a` |
| `intv-exec-sears` | Sears Super Video Arcade | 8,192 | `834339de056d42a35571cae7fd5b04d1344001e9` |
| `intv-exec-2` | Intellivision II | 8,704 | `fb821a643b7714ed4c812553cd3f668766fd44ab` |
| `intv-grom` | all | 2,048 | `f9608bb4ad1cfe3640d02844c7ad8e0bcd974917` |

The digests are published ones and were not checked against an image
([U-4304](../unknowns/U-4304-intv-firmware-image-identities.md)).

## Known limits

- No keypad on the screen and no page to change the controls (see above).
- The Intellivoice, the Entertainment Computer System and the JLP board are not
  emulated. The PAL and SECAM consoles do not run.
- There is no rewind, debugger or cheat engine for this console.

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the console, the build and the cartridge by SHA-1. Never attach a
cartridge or console ROM.
