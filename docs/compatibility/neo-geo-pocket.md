# Neo Geo Pocket / Pocket Color compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The desktop starts a Neo Geo Pocket or Neo Geo Pocket Color cartridge when
the BIOS matches the console. No game has a recorded compatibility result.

## What starts

- **Library and File → Start.** A cartridge opens when the catalogue or the
  64-byte header identifies it, when the name ends in `.ngp`, `.ngc` or
  `.npc`, or when Cartridge settings choose Neo Geo Pocket or Neo Geo Pocket
  Color. Those suffixes invite inspection. The header and the catalogue
  choose the board.
- **Console.** Auto runs every cartridge on the Pocket Color. A monochrome
  cartridge uses that BIOS's compatibility palette. Choosing Neo Geo Pocket
  starts the monochrome console, including for a colour header. The firmware
  and the game show any warning they have.
- **Saves.** The cartridge writes its own flash. Each console keeps one
  profile (clock and setup) apart from that save.

## BIOS

A stock 65,536-byte BIOS is required. TopEmu identifies it by the SHA-1 of
those bytes, not by the file name. The catalogue is firmware identity §11
in [`crates/top-core/src/ngp/mod.rs`](../../crates/top-core/src/ngp/mod.rs).
Settings → BIOS has one row per console. A missing, wrong-size, unknown or
cross-model image is refused before the running game is replaced.

| Console | Catalogue label | SHA-1 |
| --- | --- | --- |
| Neo Geo Pocket | World (En,Ja). The Japan/Europe (En,Ja) image is the same bytes. Preferred. | `470781ddb614d4eca11e5a3d8a97be0e04314af6` |
| Neo Geo Pocket | Japan, Europe (En) | `2f6429b68446536d8b03f35d02f1e98beb6460a0` |
| Neo Geo Pocket | Japan (En), beta. Accepted only when that revision is chosen explicitly. | `50db9b1c267baf88a0d969dea4f72d92e46cdfaf` |
| Neo Geo Pocket Color | World (En,Ja). Auto uses this console. | `edc13192054a59be49c6d55f83b70e2510968e86` |

## Known limits

- The link cable between two consoles is future work
  ([#310](https://github.com/Tower-of-Power/topemu/issues/310)).
- The Pocket Color connection to a Dreamcast is future work.
  The research note is
  [ngp-dreamcast-link.md](../research/ngp-dreamcast-link.md)
  ([#311](https://github.com/Tower-of-Power/topemu/issues/311));
  the endpoint is
  [#1194](https://github.com/Tower-of-Power/topemu/issues/1194).
- The wireless unit (NEOP21020) is not available. It was sold in Japan.
  The radio protocol is not documented well enough to emulate. The research
  note is [ngp-wireless-adapter.md](../research/ngp-wireless-adapter.md)
  ([#312](https://github.com/Tower-of-Power/topemu/issues/312)).
- A high-level BIOS, for a player who has no dump, is future work
  ([#309](https://github.com/Tower-of-Power/topemu/issues/309)).
  Launch uses the stock image above.

## How to report

Emulator bugs (a crash, a wrong picture, a BIOS the catalogue should
accept) belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the console, the build, and the BIOS and cartridge by SHA-1. Leave
the ROM and the BIOS out of the report.

Per-game results belong in
[Tower-of-Power/games](https://github.com/Tower-of-Power/games): one issue
per system, game and region. Titles are `[NGP] Game` or
`[NGPC] Game (Region)`. Omit `(World)`. Labels are `sys:ngp` and
`sys:ngpc`. Open a
[new game entry](https://github.com/Tower-of-Power/games/issues/new?template=new-game.yml)
or comment on the canonical issue with a
[test report](https://github.com/Tower-of-Power/games/issues/new?template=test-report.yml).
The library's report action fills the new-game form with `sys:ngp` or
`sys:ngpc`. List CRC32, MD5, SHA-1 and the file size in bytes for each
dump. Leave the ROM, BIOS, dump and any private path out of the report.

Owner-verified results: none recorded yet.
