<!-- SPDX-License-Identifier: MPL-2.0 -->
# Virtual Boy compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The desktop starts Virtual Boy cartridges with picture, sound, both direction
pads and saves. **No retail game has been run**: the launch is proven with test
programs in the session only. Expect games that do not work.

## What starts

- **Library and File → Open.** `.vb` files appear under the **Virtual Boy**
  (`VB`) sidebar row. A `.bin` or `.rom` file opens after **Virtual Boy** is
  chosen as its system, because a cartridge image has no mark of its own.
- **Size.** A cartridge image is a power of two in bytes, from 1 KiB to 16 MiB.
  Any other size is refused.
- **Firmware.** The console has none.
- **Saves.** Every cartridge gets 8 KiB of battery RAM. Its file appears in the
  saves folder once a game writes to it.

## Controls

**Settings → Controls** changes them, for every game or for one.

| Virtual Boy controller | Controller | Keyboard |
| --- | --- | --- |
| Left direction pad | D-pad | the direction keys |
| Right direction pad | right stick | T, G, F, H for up, down, left, right |
| A, B, L, R | the same buttons | the keys of those buttons |
| Select, Start | the same buttons | the keys of those buttons |

## Picture

The console shows one picture to each eye. These settings are in **Settings →
Video** and apply at once, also while a game runs.

| Setting | Choices |
| --- | --- |
| 3-D picture | left eye only (default), right eye only, side by side, or for red/blue, red/cyan or green/magenta glasses |
| Swap eyes | off (default) or on |
| Picture color | red (default), white, three sets of colors by level, or shades of blue, green or amber; pictures for glasses do not use red and white |
| Automatic colors | off (default) or on: backgrounds are colored by distance and characters by their palette |
| Color pack | on (default) or off: use your color pack for the game, if you have one |

With glasses, the red or green lens goes over your left eye.

## Color packs

The console shows one color. Packs made for the
[VBoyColor](https://github.com/yuk27/VBoyColor) project (`.vbcp`) give each
part of a game its own colors, and TopEmu reads them as they are. It comes with
none.

- Put the file beside the game with the same name (`game.vb`, `game.vbcp`), or
  anywhere in the **Packs** folder, up to three folders deep. There it must
  name the game, which packs of recent versions do.
- It is found when the game starts. If a pack is damaged or for another game, a
  message says so and the game runs without it.
- Parts that the pack does not color keep the set of colors or the shades you
  chose. With red, white or **Automatic colors** on, they get automatic colors.
- The pack changes the picture only. Saves and save states are the same with
  and without it.
- **No pack has been seen with a game yet.** What is tested is the reading of
  the format and the choice of the colors. If a game draws a separate layer
  for each eye, small parts of the right eye can have other colors than the left
  one.

## Cheats, achievements, and debugger

- **Cheats.** RAM cheats (`ADDRESS:VALUE`, byte or little-endian 16-bit word)
  target Work RAM (`05000000`–`0500FFFF`) and Cartridge RAM
  (`06000000`–`0600FFFF`, clamped to mounted save RAM). Applied at display-frame
  start and kept out of save states.
- **RetroAchievements.** Console ID `28` (`RC_CONSOLE_VIRTUAL_BOY`): Work RAM
  at `$000000`–`$00FFFF` and Cartridge RAM at `$010000`–`$01FFFF`.
- **Debugger.** Processor and memory views, VIP viewers (worlds, objects,
  character tables, background maps, frame buffers, column table, brightness),
  VSU sound-chip view (six channels, wave/modulation tables, sweep, noise),
  and board hardware view (timer, game pad with low-battery toggle, link port,
  wait control, and interrupt lines).

## Known limits

- The link port behaves as if no cable were connected.
- Speed was measured on synthetic Exact-profile workloads (`top-bench`:
  8.89× real time idle, 2.42× typical, 2.55× heavy, 1.39× heavy with
  automatic colors on `x86_64-linux`); no Play profile is planned.
- The [open questions](../unknowns/README.md) about the hardware are `U-4120` to
  `U-4135`.

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the build and the cartridge by SHA-1. Never attach a cartridge image.
