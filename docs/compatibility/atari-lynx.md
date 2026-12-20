<!-- SPDX-License-Identifier: MPL-2.0 -->
# Atari Lynx compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The desktop opens Atari Lynx cartridges (`.lnx`, `LNX2`, `.lyx`) and BLL `.o`
executables (`BS93`). No retail game has a recorded compatibility result yet.

## What starts

- **Library and File → Open.** Cartridges appear under the **Atari Lynx**
  (`LYNX`) sidebar row. Loose files and archive members (`.zip`, `.7z`) share
  the single `top_cart::lynx::resolve` resolver; no header or sizing heuristic
  is duplicated in the desktop host.
- **Unlisted raw `.lyx` geometry dialog.** When an unlisted raw `.lyx` image
  fits more than one bank layout (for example 512 KiB single-bank vs AUDIN
  dual-bank), the desktop opens an explicit geometry dialog listing the
  candidates and persists the chosen layout per game. Cancelling leaves any
  running session untouched.
- **Hardware model & display orientation.** Select **Atari Lynx I** or
  **Atari Lynx II** (default **Auto (Lynx II)**, honoring `LNX2` model flags).
  Window aspect and portrait/landscape orientation follow
  `CoreSession::av_info()` (`160×102` vs `102×160`), with live **Display
  rotation** overrides (`Auto`, `Landscape`, `Clockwise (90°)`,
  `Counterclockwise (90°)`), integer fixed-point **LCD ghosting**, **Palette /
  DAC profile** (provisional linear rev 1), opt-in **Follow the flip**, and
  **Lynx II backlight**.
- **BLL `.o` direct load (`HACK-0029`).** Controlled by a toggle in
  *Settings → Atari Lynx → General*. Refused under integrity claims
  (`Hardcore`, `Ranked`, `Verify`).
- **Saves, controls, and cheats.** Serial Microwire EEPROM (`.e2p`) and Bank-1
  NVRAM (`.nvram`) persist in separate files in the Saves folder. Dedicated
  9-button **Atari Lynx controls** map the D-pad, `B`, `A`, `Option 1`,
  `Option 2`, and `Pause`. RAM and ROM cheats are supported via
  `top_cheats::System::Lynx`.

## Boot ROM

Stock cartridges require a verified 512-byte Atari Lynx boot ROM configured in
**Settings → BIOS** (`lynx-boot` slot). Missing, wrong-length, unreadable, or
unverified dumps refuse stock cartridge launch cleanly before touching any
running game.

| Slot | Console | Bytes | Verified SHA-1 |
| --- | --- | --- | --- |
| `lynx-boot` | Atari Lynx I / II (Stock) | 512 | `e4ed47fae31693e016b081c6bda48da5b70d7ccb` |
| `lynx-boot` | Atari Lynx I / II (Stock, alternate dump) | 512 | `de60f2263851bbe10e5801ef8f6c357a4bc077e6` |

## Known limits

- ComLynx multiplayer link UI is tracked in
  [#412](https://github.com/Tower-of-Power/topemu/issues/412).
- Atari Lynx RetroAchievements memory map and hash integration is tracked in
  [#727](https://github.com/Tower-of-Power/topemu/issues/727).
- RetroHQ GameDrive / LynxSD and BennVenn ElCheapoSD flashcart APIs are
  refused explicitly as unsupported hardware.

## How to report

Emulator bugs (crashes, Mikey/Suzy video or audio glitches, save issues, or
boot ROM validation problems) belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the hardware model (`Lynx I` / `Lynx II`), build, boot ROM SHA-1, and
cartridge by SHA-1. Never attach ROM or boot ROM bytes.

Per-game results belong in
[Tower-of-Power/games](https://github.com/Tower-of-Power/games): one issue per
system, game, and region. Titles are `[LYNX] Game` or `[LYNX] Game (Region)`.
Omit `(World)`. Label is `sys:lynx`. Open a
[new game entry](https://github.com/Tower-of-Power/games/issues/new?template=new-game.yml)
or comment on the canonical issue with a
[test report](https://github.com/Tower-of-Power/games/issues/new?template=test-report.yml).
The library's report action fills the new-game form with `sys:lynx`. List
CRC32, MD5, SHA-1, and the file size in bytes for each dump, with no ROM, boot
ROM, or private paths.

Owner-verified results: none recorded yet.
