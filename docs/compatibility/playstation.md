<!-- SPDX-License-Identifier: MPL-2.0 -->
# PlayStation compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The desktop starts PlayStation discs with picture, sound, both controllers and
slot saves. Three retail games have been played for a few minutes each, with
the North American 3.0 BIOS (`scph5501`, SHA-1
`0555c6fae8906f3f09baf5988f00e55f88e9f30b`). No other game has been tried.
Expect games that do not work.

## Games played

Played with scripted input and without a window, on builds of 2027-01-01. The
sound was measured, not listened to.

| Game | SHA-1 of the CHD | What was seen |
| --- | --- | --- |
| Ridge Racer (USA) | `0737af9c6531e7a141666c63a1e3c7e78baeb693` | Menu, a full race to the results, ranking, demo; the disc's music plays |
| Castlevania: Symphony of the Night (USA) | `beb306b74177f5961ea2770d050da57bd88248e8` | Opening video, title, memory card screen, name entry, first stage, the dialogue with voices |
| Crash Bandicoot (USA) | `92fc3e5221eb63b805bcc6236cb0454f808181d3` | Title, first level, crates, lost lives, the map and the level again |

- **Ridge Racer shows gaps in the road near the camera.** They are the game's
  own: in MAME, from the same moment, it sends the same 12 drawing lists. One of
  the triangles is 520 lines high, beyond the chip's limit of 511, so it is not
  drawn.
- **Castlevania's title is silent.** The game starts no voice there and sends
  the drive no command to play; it only asks for its status. Not compared with
  a console.
- **Crash Bandicoot goes black for 3 to 5 seconds** before a level and after
  the game is over. The disc is read all through it: these are level loads.
- **The BIOS without a disc** shows its logo, plays its sound and comes to the
  main menu. The menu's buttons were not tried, and the desktop does not start
  the console without a disc.
- **Speed.** The games ran at 17 to 30 fields per second on a busy machine,
  where 60 is full speed
  ([#5326](https://github.com/Tower-of-Power/topemu/issues/5326)).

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
- **Memory cards.** Each slot has a card, and all games share the two. The file
  of a card, a plain image of 131,072 bytes, appears in the saves folder when a
  game first writes to it. After loading a slot save that holds other card
  contents, the file is left as it is until the game starts again.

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

- No analog pad, mouse, multitap or light gun.
- A memory card cannot be changed while the game runs.
- No rewind, run-ahead, debugger, cheats or achievements.
- The [open questions](../unknowns/README.md) about the hardware are `U-4500` to
  `U-4588`.

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the build and the disc by hash. Never attach a disc or BIOS image.
