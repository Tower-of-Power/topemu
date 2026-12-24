<!-- SPDX-License-Identifier: MPL-2.0 -->
# PlayStation compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The desktop starts PlayStation discs with picture, sound, both controllers and
slot saves. **Neither a retail game nor the console's own BIOS has been run**:
the launch is proven with built test data only. Expect games that do not work.

## What starts

- **Library and File → Open.** Disc images appear under the **PlayStation**
  (`PS1`) sidebar row, in the same formats as the other disc consoles. The
  console does not start without a disc.
- **Several discs.** A numbered set or a playlist starts as one game, with one
  list of slot saves. The disc can be changed while the game runs.
- **Region.** A console plays only the discs of its own region. The console
  region follows the disc; a disc that names none gets a North American
  console. **Console region** in the game options overrides it.
- **BIOS.** Required, one for each region: Japan, North America and Europe. Each
  is 524,288 bytes and is recognized by its SHA-1, never by its file name.
  When one is missing, the app names it and lists the digests it accepts. The
  accepted images are in `crates/top-psx/src/firmware.rs`.

## Controls

Both ports have the digital pad.

| PlayStation controller | Controller |
| --- | --- |
| Direction buttons | D-pad |
| Cross, Circle, Square, Triangle | the bottom, right, left and top buttons |
| L1, R1 | the shoulder buttons |
| L2, R2 | the triggers |
| Select, Start | the same buttons |

## Known limits

- **Memory cards are not saved.** Both slots read their card file when the
  console starts, but nothing is written back: what a game saves to a card is
  lost when it closes. Use slot saves.
- No analog pad, mouse, multitap or light gun.
- A memory card cannot be changed while the game runs.
- No rewind, run-ahead, debugger, cheats or achievements.
- The [open questions](../unknowns/README.md) about the hardware are `U-4500` to
  `U-4588`.

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the build and the disc by hash. Never attach a disc or BIOS image.
