<!-- SPDX-License-Identifier: MPL-2.0 -->
# Mattel Intellivision compatibility

[Compatibility index and legend](README.md)

Automated sweep: **No sweep yet**.

The emulator runs Mattel Intellivision cartridges on an Exact, cycle-stepped
CP1610/STIC/AY-3-8914 machine with optional Intellivoice, ECS and JLP hardware.
No retail game has been run in an automated sweep yet: the console's proprietary
ROM images are not in the project firmware pool, so launch, peripherals,
debugger, cheats and performance are proven with synthetic programs and unit
tests.

## What works

- **Library and File → Open.** Cartridges appear under the **Intellivision**
  (`INTV`) sidebar row. `.int` and `.itv` files are recognised by name. A
  `.bin` or `.rom` file is recognised when it is an Intellicart container, or a
  known image of up to 32 KiB. Another image opens after **Intellivision** is
  chosen as its system.
- **Cartridge maps and boards.**
  - Plain `.bin` / `.int` / `.itv` images resolve their address map from a
    sidecar `.cfg` file with the same stem in the same folder, or from the
    built-in hash table of original-era cartridge maps; unknown images fall back
    to the standard map and report that in game status. (`.cfg` sidecars are not
    read from inside archives.)
  - `.rom` Intellicart containers support windowed memory attributes and bank
    switching; 4K page flipping is supported on mapped ROMs.
  - **JLP** cartridges (`.cfg` `[vars]` `jlp`, `jlp_accel`, `jlp_flash`) support
    16-bit extra RAM (`$8040..=$9F7F`), multiply/divide/CRC-16/PRNG hardware
    accelerators (`$9F80..=$9FFF`) and persistent row/sector flash save files
    (`intv-<key>.jlp`, ADR-0070).
  - Device-bound encrypted LTO Flash images are refused with a clear error.
- **Console models and television standards.**
  - **Intellivision** (Master Component), **Sears Super Video Arcade** and
    **Intellivision II** (with its 256-word Executive extension at
    `$0400..=$04FF`).
  - **NTSC** (3.579545 MHz crystal, 262 lines × 57 cycles, 59.92 Hz on the
    161,079,525 Hz grid) and **PAL** (4 MHz crystal, 312 lines × 64 cycles,
    50.08 Hz on the 16 MHz grid; see [U-4305](../unknowns/U-4305-intv-pal-secam-timing-and-palette.md)
    and [U-4318](../unknowns/U-4318-intv-pal-stic-windows-busrq-and-audio.md)).
- **Peripherals.**
  - **Intellivoice:** SP0256-012 speech processor and SPB640 64-decle FIFO
    (`$0080..=$0081`), clocked from the 3.12 MHz speech rate and mixed into
    48 kHz PCM.
  - **Entertainment Computer System (ECS):** second AY-3-8917 PSG
    (`$00F0..=$00FF`), 2 KiB RAM (`$4000..=$47FF`), three paged 4K ROM windows
    (`$2000`, `$7000`, `$E000`), two extra hand controllers, and the ECS
    computer and 49-key music synthesizer keyboards (for console games that scan
    them; BASIC computer cassette/printer peripherals are out of scope).
- **Controls.** The first player has the left hand controller and the second
  player the right one (with ECS ports 2 and 3 mapped to additional gamepads
  when ECS is fitted in controller mode).

  | Hand controller | Controller | Keys, player 1 | Keys, player 2 |
  | --- | --- | --- | --- |
  | Disc | left stick (16 directions) or D-pad (8) | arrows | I J K L |
  | Top buttons | left face button | A | N |
  | Bottom left button | bottom face button | S | M |
  | Bottom right button | right face button | D | full stop |

- **Keypad.** An on-screen keypad for each hand controller, and these keyboard
  keys. **Keypad** in the **Game** menu shows or hides it at any time. The status
  bar also has a prompt that opens it, but only until play begins: the prompt
  goes away after a key of the keypad and then a move of the disc or an action
  button. **Choose picture…** in the keypad window shows a PNG file of your own,
  such as a scan of the game's overlay card, and the choice is kept for that
  game. **Keys on the picture** places the twelve keys on the card, and **Key
  area** moves them to where the card has them. A picture much wider or taller
  than a card stays above the keys. The project ships no card pictures
  ([ADR-0067](../adr/0067-keypads-and-keyboards.md) §6).

  | Keypad | Player 1 | Player 2 |
  | --- | --- | --- |
  | 0 to 9 | number row | numeric keypad |
  | Clear | `[` | numeric `*` |
  | Enter | `]` | numeric Enter |

  These are places on a US keyboard. The full stop of player 2 (bottom right
  button) is also the default shortcut that advances one frame; rebind that
  shortcut in Settings when player 2 uses the keyboard.
- **Debugger.** CP1610 registers, flags (`S`, `Z`, `O`, `C`, `I`, `D`),
  `SDBD`-aware disassembly, breakpoints, word-oriented bus watchpoints,
  instruction/over/out/line/field stepping, memory views (Bus, System RAM,
  Scratch RAM, GRAM, GROM), STIC viewer (BACKTAB, GROM/GRAM cards, MOBs,
  collisions, frame schedule), sound viewer (main + ECS PSG) and Intellivoice
  microcode/FIFO viewer.
- **Cheats and RetroAchievements memory map.**
  - Raw RAM cheats (`intv` key, `ADDRESS:VALUE` in CP1610 word addresses) target
    8-bit Scratch RAM (`$0100..=$01EF`, byte values only), 16-bit System RAM
    (`$0200..=$035F`, byte or 16-bit word values), 8-bit ECS RAM
    (`$4000..=$47FF` when attached, byte values only), and mounted cartridge or
    active JLP RAM respecting cell width. Enabled cheats apply once at field
    entry, mark the session as `MachineAltering` until a clean cold boot (so
    shared claim admission refuses Hardcore, Ranked and Verify), and are
    refused whenever the session integrity gate or a Hardcore hook is active.
  - Read-only `MemoryMap` views expose Scratch RAM, System RAM, GRAM and
    optional ECS RAM.
  - `AchievementMemory` implements the `rcheevos` `v12.5.0` Console 45
    (`RC_CONSOLE_INTELLIVISION`) flattened memory layout (128-byte zero padding
    at `$000000..=$00007F`, followed by the 64K-word bus as 4-byte little-endian
    words at `0x80 + addr * 4`). `achievement_map_id()` reports `Some(45)` while
    `achievement_console()` stays `None` until desktop cartridge identification
    and capture support land ([ADR-0022](../adr/0022-retroachievements.md) §4).
- **Performance.** Measured on Intel N100 (CPU 3, locked release) with
  `top-bench` Exact workloads (`intv-ntsc`: 0.97 ms/field, 17.2× real time;
  `intv-pal`: 1.22 ms/field, 16.3× real time; `intv-ecs-ntsc`: 1.18 ms/field,
  14.2× real time). Exact remains the only execution profile (plan D12); see
  [docs/tools/top-bench.md](../tools/top-bench.md#mattel-intellivision).

## ROM images

Games of the original era need two images (there is no high-level Executive
replacement): the Executive of the chosen console and the graphics ROM (GROM).
Intellivoice and ECS require their own ROM images only when attached. Choose
them in **Settings → BIOS**, or put them in the BIOS folder under any name. A
launch without required images is refused and names each missing image by length
and SHA-1.

| Slot / Role | Console / Unit | Bytes | SHA-1 |
| --- | --- | ---: | --- |
| `intv-exec` | Intellivision | 8,192 | `5a65b922b562cb1f57dab51b73151283f0e20c7a` |
| `intv-exec-sears` | Sears Super Video Arcade | 8,192 | `834339de056d42a35571cae7fd5b04d1344001e9` |
| `intv-exec-2` | Intellivision II | 8,704 | `fb821a643b7714ed4c812553cd3f668766fd44ab` |
| `intv-grom` | All consoles | 2,048 | `f9608bb4ad1cfe3640d02844c7ad8e0bcd974917` |
| `intv-speech` | Intellivoice (optional) | 2,048 | `618563e512ff5665183664f52270fa9606c9d289` |
| ECS `$2000` | ECS (optional) | 8,192 | `083a3e7405b8f8b4b8a5003ca9c31b8d824b535c` |
| ECS `$7000` | ECS (optional) | 8,192 | `eda44a8476fdada1ae90fba0d0287611e2efa074` |
| ECS `$E000` | ECS (optional) | 8,192 | `b3c14955f56c57e6f0d8fbb695771946cfcf6582` |

### Homebrew without ROM images

TopEmu has its own boot firmware and its own graphics ROM
([`top-intv::open_firmware`](../../crates/top-intv/src/open_firmware.rs)). They
stand in when the Executive or the graphics ROM is missing and the cartridge can
run without the Executive: it has boot ROM at `$7000` or `$4800`, or code after
its title, and no direct jump or call to an Executive routine. **Boot firmware →
Always open** in the console settings uses them for any cartridge, but not with
the ECS.

- With **Automatic**, the original images win whenever both are present.
- The check for jumps and calls also reads data, so it can refuse a program that would
  run. **Always open** starts it.
- Hardcore, Ranked and Verify are refused with the open firmware. The board
  status and the diagnostic log say that it is in use.
- Saved states of the original and of the open firmware do not mix.
- Letters, digits and signs are at their usual cards 0 to 94. The shapes in
  cards 95 to 177 are not those of the original ROM, and cards 178 to 255 are
  blank.
- The open firmware does not load the graphics RAM pictures of the cartridge
  header, does not wait for a key at the title, and has no Executive routines.
- What the original Executive accepts as boot ROM is not known
  ([U-4319](../unknowns/U-4319-intv-executive-boot-rom-check.md)).

The Intellivision II combined image digest is a published value awaiting
confirmation against an owner-supplied image
([U-4304](../unknowns/U-4304-intv-firmware-image-identities.md)).

## Known limits

- No automated retail sweep yet (no proprietary firmware or cartridges in the
  project pool).
- The open boot firmware was tested with programs written for this project, not
  with released homebrew.
- No rewind ring, desktop cheat panel wiring, or desktop RetroAchievements game
  identification/submission yet (`achievement_console()` remains `None`).
- SECAM console standard is not yet modelled.

## How to report

Emulator bugs belong on
[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).
Name the console, peripherals, build and cartridge by SHA-1. Never attach a
cartridge or console ROM.
