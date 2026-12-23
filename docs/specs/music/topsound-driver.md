<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — topsound MD Z80 driver contract

- Status: M14-2 schedule and M14-10 standalone ROM, **emulated profile,
  hardware unqualified**. M14-11 qualifies the homebrew host contract.
- Authority: [ADR-0018 D8](../../adr/0018-music-editor.md#d8--measure-the-driver-schedule-first)

## Scheduled player

The [0BSD player and build instructions](../../../firmware/md-sound/README.md)
and [headless measurement](../../../crates/top-core/tests/md_sound.rs)
define this profile. Confidence is `single-source` for the TopEmu model
using `TableKind::Exact`. The timing constants and capacities qualify
that table kind.
Both the build script and test check the
[cart digests](../../../firmware/md-sound/sha256).
The standalone export embeds a separate set of
[SHA-pinned fragments](../../../firmware/md-sound/runtime.sha256).

The test runs four song ticks and a fifth stop marker per image with
`Inspect` Exact. NTSC uses the early board. PAL uses the same base with
PAL timing, version 1 and the TMSS lock with direct cartridge boot to
exercise the aligned unlock. Both use H32, 224 lines and forced blank.
The 68k sleeps between
interrupts. The observer reads the Z80 INT edge, marker stores, bank reads,
DMA and BUSREQ effects and the YM/PSG device facts. It checks every port
and byte against an independent expansion of the uncompressed records.

### Schedule and RAM

One tick is one field, 896,040 MCLK NTSC or 1,070,460 MCLK PAL. One Z80
T is 15 MCLK. The IM 1 handler writes $1FF0 at entry. The first such effect
defines time zero and successive markers delimit half-open ticks. INT to
marker measured 410–455 MCLK including HALT sampling, 13 T entry and 13 T
store. The player discards the return PC, reads a two-byte count and starts
slot zero 60 T after the marker. It writes $1FF1 in 13 T after the final
slot, then takes 8 T to retire EI and HALT. Charge 81 T beyond the slots
from marker to idle. The table measures margin from there to the next INT
assertion. Never budget the pulse itself as extra time. BUSREQ spanning
the roughly 171–177 T pulse can lose the tick. The one-slot idle record
retires HALT nominally 202 T after the marker. With the earliest marker this
is more than 229 T after INT, past the
maximum measured 177 T pulse. The tone cart tests an idle record
followed by three tone ticks, then stop. See [Z80 §§12–15](../../../crates/top-z80/src/lib.rs).

The feasibility build uses 221 bytes of code including vector padding
(363 with DAC), two marker bytes and two stack bytes at
$1FFE–1FFF. No staging, refill or sample buffer is used. Each ROM byte
costs a six-T memory cycle including three T of arbitration. A load through
HL plus pointer increment costs 16 T. Charge the 68k eight clocks per bank
byte in the selected [bus model](../../../crates/top-core/src/md/board.rs).

* **Plain, 121 T per slot.** From slot start the FM address and data
  take effect at +60 and +87 T. PSG takes effect at +79 T, three T
  before bridge retirement. One FM pair, one PSG byte or the idle tag
  consumes a slot.
* **DAC, 315 T per slot.** Select $2A in setup. Enable or disable DAC
  through a scheduled $2B companion.
  Each sample takes effect at +29 T. An FM companion selects at +125 T,
  writes at +152 T and restores $2A at +252 T. A PSG companion takes
  effect at +118 T. A DAC-only slot leaves
  the latch selected. The crossing replaces one companion with a bank
  switch, keeping the sample. Nine writes cost 99 T including eight
  rotates and a clear, plus 10 T to set DE to $6000 and 20 T to reset
  HL and DE. Padding equalizes the paths. The switch adds zero sample
  delay in the measured runs. A plain switch adds 136 T to its final slot.

### Measured budgets

Values paired with a slash give **idle / loaded** 68k results. Strobes
count all song-time address, data and PSG effects, including DAC restores.
Jitter is maximum absolute error per strobe against first marker plus
field number times field length plus the nominal offset above. It includes
marker drift. DAC gaps include the transition between fields. All time
columns use MCLK. Margin is nominal from the done marker +8 T to the next INT.
B/min floors the repeated tick rate at 53,693,175 or
53,203,424 MCLK/s, excluding boot and the two-byte terminator.

| Fixture | Slots used / capacity | Strobes | B/tick | B/min | Min nominal margin (+8 T) | Max jitter | Max DAC gap |
|---|---:|---:|---:|---:|---:|---:|---:|
| NTSC tone | 3 / 492 | 3 | 8 | 28,762 | 888,925 / 888,220 | 30 / 735 | — |
| PAL tone | 3 / 588 | 3 | 8 | 23,856 | 1,063,360 / 1,062,910 | 30 / 450 | — |
| NTSC dense FM | 492 / 492 | 984 | 1,478 | 5,313,948 | 1,390 / 790 | 30 / 630 | — |
| PAL dense FM | 588 / 588 | 1,176 | 1,766 | 5,266,366 | 1,570 / 1,000 | 30 / 585 | — |
| NTSC DAC + FM | 189 / 189 | 708 | 726 | 2,610,234 | 1,360 / 955 | 30 / 405 | 7,770 / 7,530 |
| PAL DAC + FM | 226 / 226 | 856 | 874 | 2,606,344 | 940 / 550 | 30 / 405 | 7,350 / 7,170 |

The tone idle record uses one slot and three bytes with zero strobes.
The DAC fixture exchanges one FM pair for a PSG companion on its second
field, reducing that field by two strobes and one byte.
The DAC bank fixture has identical slot timing. Its crossing tick uses 705 strobes
and 725 bytes NTSC (2,606,639 B/min), 853 strobes and 873 bytes PAL
(2,603,362 B/min). The plain bank fixture uses a final bank slot after
82 FM pairs, leaving a minimum measured margin of 741,295 MCLK NTSC
and 915,715 MCLK PAL under the loaded schedule. The last 16 slots of each DAC tick have no companion.
The maximum measured FM companions are therefore 173 / 210 for NTSC / PAL,
one fewer during the switch. Slots repeat every 4,725 MCLK within a field.
With the VBlank gap the sustained rates are 11,325.40 and 11,232.53
samples/s respectively. An extra slot exceeds the idle margin at capacity.
The compiler subtracts the caller's host reserve in whole slots from
these idle-68k capacities, with zero reserve by default. In DAC streams
the final 16 service slots have no companion. Bank placement and the
switch slot belong to the ROM exporter. The loaded fixture qualifies
only its stated host schedule. See the [YM spacings](engine.md#time-and-events).

### Host load

The loaded [68k handler](../../../firmware/md-sound/cart.s) starts one
eight-word ROM-to-VRAM DMA per VBlank, then asserts BUSREQ once, polls
BUSACK, executes one NOP and releases. It sweeps 0, 5, 10 and 15 extra
DBRA iterations. The table gives measured effect windows relative to INT
in MCLK. DMA spans the final command beat to the last source read. BUSREQ
spans assertion to release, including grant latency.

| Region | DMA start | Max DMA span | BUSREQ start | Max BUSREQ span | Latest release |
|---|---:|---:|---:|---:|---:|
| NTSC | 1,222–2,348 | 378 | 1,726–2,894 | 462 | 3,286 |
| PAL | 1,222–2,338 | 378 | 1,726–2,863 | 252 | 3,115 |

The maximum measured added Z80 time from marker to HALT
is 735 / 465 MCLK for tone, 615 / 570 for dense FM and 405 / 405 for DAC
(NTSC / PAL). DMA stalls a pending bridge transaction. BUSREQ can also
stop private execution. The combined delay includes any further waits on
the PSG bridge during 68k activity. Only this combination and these phases
are supported here. Do not extrapolate to active display, arbitrary DMA
sizes, interrupt masking, or arbitrary bus holds.
[U-0920](../../unknowns/U-0920-topsound-dac-jitter.md)
and [U-0921](../../unknowns/U-0921-topsound-z80-ym-spacing.md) remain open.

## MD homebrew package

`top-music export song.topsong --package DIR` writes the Z80 driver,
song blob and 68000 routines with C and GNU as declarations. Link the
blob at `$7FF0` so its 16-byte header precedes the first tick at
`$8000`. The host supplies VBlank service and reserves the Z80 and
YM/PSG while active. Use `--host-reserve N` to subtract whole slots
from each idle field budget. The [package README](../../../firmware/md-sound/package/package.md)
defines the ABI and measured host limits. The L2 harness assembles the
package's example host and checks its scheduled strobes and PCM.

## Neo Geo CD homebrew package

`top-music export song.topsong --package DIR` for an `ngcd` song writes
`z80.bin` (the 0BSD Z80 player plus the field stream), `pcm.bin` (the
packed ADPCM-A image), `loader.bin` (the 0BSD position-independent
68000 loader), the loader and player assembly sources, a C header and
GNU include file, the README and the 0BSD licence. Every shipped file
is licensed under 0BSD (see `LICENSE`). NGCD has only the `ngcd-v1`
profile, so `--region` is rejected for this target.

The loader follows the standard m68k C stack ABI, preserves callee-saved
registers, uploads PCM RAM through the `$E00000` aperture (bank 0,
then bank 1 past 512 KiB, up to 1 MiB), uploads the Z80 image under
sound-CPU reset and polls the mailbox at `$320000` until the player
posts READY (1); the host must disable (`$FF016F` nonzero) or kick the
watchdog during large uploads. The host then calls the tick entry once per LSPC
VBlank (level 1, `$FF0004` = `$0030`, acknowledge bit 2 at
`$3C000C`); each call writes one command byte to `$320000`, which
pulses the Z80 NMI at `$0066`. The player records the command, clears
the latch and dispatches one field: a little-endian strobe count,
that many `(port, value)` pairs for YM2610 ports `$04`–`$07`, then a
little-endian next-record address. Count `$FFFF` (or a stop command)
runs the mute sequence — FM key-off at A:`$28`, SSG mixer `$07` =
`$3F` with channel volumes zeroed, ADPCM-A key-off `B:$00` = `$BF` —
posts STOPPED (0) and parks until a restart command (which posts
READY (1) and rewinds the stream). After each
dispatched field the player posts PLAYING (2). It writes an
incrementing marker byte to `$FE00` at every dispatch and keeps its
stack at `$FFF0`, clear of the stream limit `$FE00`.

Confirmed timing on the NGCD core: the first strobe lands 159 Z80
T-states after the marker and consecutive strobes are 76 T-states
apart (152 YM2610 clocks, above the 83-clock busy wait), for at most
879 strobes per field after a 640 T per-field reserve for NMI entry,
wait checks and footer dispatch. The constants are `FIRST_WRITE_T` and
`SLOT_T` in `crates/top-music/src/compiler/ngcd.rs`; the 76 T slot
is a multiple of four T and every dispatch path is congruent modulo
four T, so the HALT polling phase repeats and intra-field spacing
has zero jitter. The [L2 harness](../../../crates/top-core/tests/ngcd_music_l2.rs)
boots a synthetic system ROM with no stock firmware, uploads the
package through the loader over a 512 KiB image, and checks a
one-shot FM/SSG/ADPCM-A song, a three-pass loop, host stop/restart
mailbox commands, and a full-capacity (879-strobe) field for exact
strobe sequence, PCM RAM contents (`ngcd_ram_slice`) including a
multi-bank upload past 512 KiB, and bit-exact 48 kHz PCM against an
`NgcdRig` replay of the captured strobes.

Standalone disc export (`rom::export`) rejects `System::Ngcd`
because the minimum bootable disc layout is still open in
[U-0922](../../unknowns/U-0922-ngcd-music-disc-boot.md); only the
host-loaded package is available.

## Standalone MD cartridge

| ROM offset | Content |
|---|---|
| `$0000–$01FF` | 68000 vectors and standard cartridge header |
| `$0200` | 0BSD startup, title screen and font |
| `$1FFE` | Big-endian Z80 player size |
| `$2000` | 0BSD Z80 player, plain or DAC variant |
| `$4000` | 0BSD notice |
| `$8000` onward | Little-endian tick counts and byte-coded slots from the compiler, with PCM bytes inline in DAC mode |

Both title fields and the title screen use the first 48 characters of
`ext.metadata.title`, uppercased, padded with spaces and mapped to
`A–Z`, `0–9`, space, dash or `?`. The default title is `TOPSOUND`.
The header advertises `JU` for NTSC or `E` for PAL, includes the last ROM
byte address and sums big-endian words from `$0200` through the final
even-length pad. A region override recompiles the song in that profile.

The 68000 unlocks TMSS when the hardware version nibble is nonzero,
initializes the H32 title screen before releasing the Z80, then stops
with interrupts masked. Playback runs with display enabled and no 68000
DMA, BUSREQ or other host traffic. In the export player, the IM 1 handler
pops the return PC before the marker, moving the marker 10 T later than
the feasibility handler. The first slot still begins 60 T after the
marker. After `$1FF1`, adjust the path to HALT by up to 49 T plain or
48 T DAC so the total path from interrupt acceptance to HALT is a
multiple of four T. Both field lengths are multiples of a four-T HALT
cycle. This keeps the marker phase fixed across changes in record length.

Use linear ROM up to 4 MiB. Keep each tick record contiguous in a
32 KiB bank. When the following record and its trailer would exceed the
window, finish the previous record with tag 5 and the new bank byte.
The player skips the unused bytes and continues at the new bank's
`$8000`. In DAC mode the control replaces the last reserved companion
and preserves its sample. In plain mode it replaces an empty tick's
idle slot or adds a slot after the final write.

For a looping subsong, the final record instead ends with tag 7, a bank
byte and a little-endian Z80 window address. The player reads the
destination before changing banks and starts the next field at the
compiler's `loop_tick`. The control writes no YM or PSG registers, so
the chips and their latches carry over into each pass. The DAC path stays
315 T. The destination fetch costs 46 T (three 10 T ROM reads, two
6 T increments and a 4 T exchange). The high byte needs no following
increment because the exchange replaces the source pointer. The plain
loop takes 289 T including the 24 T slot tail, 168 T above an ordinary
121 T slot. Both plain
controls add a multiple of four T, preserving the interrupt phase.
The exporter checks the plain field budget before appending a control.

For a one-shot subsong, the zero count emits a final tick marker and
starts a short stop sequence that mutes the PSG, disables DAC if used and
keys off all six FM channels. The Z80 then halts.

## SMS, Game Gear and SG-1000

The cartridge runs the authored [native Z80 player](../../../firmware/sms-sound/player.s)
on the console. It parks in interruptible HALT between VBlanks, acknowledges
the VDP status at `$BF`, and stores a marker at `$C3E0` for each field.
The first such store defines the song epoch. Startup selects 192-line mode
with the display blanked and VBlank interrupts enabled. The power-on
interval before the first field is part of the cartridge's board timing.
The Game Gear configuration enables both sides of all four PSG voices with
a startup write of $FF to port $06. Other boards skip that write.

A field record is a count (0–254), then that many `port, value` byte
pairs, then a little-endian next address and an eight-bit next page.
Count zero has no writes but still advances. Count 255 ends one-shot
playback and mutes the installed sound sources. Use `$7F` for PSG, `$06`
for GG stereo and `$F0`–`$F2` for the Japanese SMS FM unit. Each field
is contiguous. A looping final record points to the compiler's loop
field and leaves chip and sample-grid state live.

SMS and GG place short scores in the linear 32 KiB image. Larger images
hold score data in 16 KiB pages starting at page 2. The player runs in
the fixed first KiB and maps the next record into `$8000`–`$BFFF` using
`$FFFF`. The exporter caps Sega-mapper images at 1 MiB. SG-1000 uses its
linear ROM space up to 48 KiB. It has no Sega page latches.

SMS and GG carry a `TMR SEGA` header at `$7FF0`. Use region 4 for export
SMS, 3 for Japanese SMS-FM, and 6 for export GG. Store the little-endian
16-bit sum of the bytes in the header's checksum range, excluding the
header. The 1 MiB form uses the 32 KiB checksum range for compatibility
with export firmware revisions that mishandle size code 2.
`SMS system and firmware` (`crates/top-core/src/sms/bios.rs`)

| Path | Z80 T-states in the emulated profile |
|---|---:|
| Interrupt acceptance, vector jump, PC discard, status read and marker store | 57 |
| Field count dispatch from marker to first slot | 48 |
| First slot to I/O effect | 38 |
| Repeated slot, including nine NOPs and the balanced counter branch | 88 |
| Footer, page change and wait setup | 87 |
| Interrupt entry through the next HALT with no writes | 192 |
| NTSC / PAL SMS field period | 59,736 / 71,364 |

The 88-T spacing exceeds the YM2413's 12-clock address and 84-clock data
waits and the modeled TI PSG write gap. All active-slot and blank-field
paths preserve the HALT polling phase. The measured first-write offset is
86 T from the marker. `YM2413 bus waits` (`crates/top-ym2413/src/bus.rs`)

The [L2 harness](../../../crates/top-core/tests/sms_music_l2.rs) checks
NTSC and PAL SMS, GG stereo, SG-1000, SMS-FM rhythm and a backward
banked SMS-FM loop. It observes the effect tick of every port write and
every field marker, checks strobe counts and order, and compares core
PCM with the scheduled rig at the same board-clock phase. The supported
jitter budget is **0 reference ticks** in the tested core. Physical timing
and BIOS coverage remain [U-0925](../../unknowns/U-0925-topsound-sms-board-timing.md).

## Atari 2600 cartridge

`top-music export song.topsong --rom out.a26` for an `a2600` song writes a
cartridge of one to eight 4 KiB banks mapped at `$F000`: one bank without a
hot spot, then F8, F6 and F4 for two, four and eight banks. The
[authored 6502 player](../../../firmware/a2600-sound/player.s) is in every
bank at the same addresses, so the CPU crosses a bank switch in the middle
of the code. Its README defines the stream and the layout. `--region pal`
selects the 312-line field and retunes the notes.

The player owns the picture: it keeps the screen blank and runs VSYNC. One
field is exactly the profile's line count, and the six audio registers are
written on six consecutive scanlines of each field. Each write is the first
instruction after a WSYNC release, so it affects the same colour clock of its
line.

| Field line | Work |
|---:|---|
| 0 | VSYNC on |
| 1 | optional jump record |
| 2 | decode the header, VSYNC stays on |
| 3 | VSYNC off, prepare write slot 0 |
| 4 + k | write slot k (k = 0..=5), the first instruction of the line, a four-cycle `STA zp,X` that completes in CPU cycle 4 and affects colour clock 12 |
| 10 … | wait for the end of the field |

A field's writes take slots in order and the player aims unused slots at a
RAM byte, so every field takes the same time. The compiler
([`compiler::tia`](../../../crates/top-music/src/compiler/tia.rs)) and the
rig use the same constants (`FIRST_WRITE_LINE`, `WRITE_CLOCK`, `SLOTS`). The
effect tick of slot k of field f is `f × field + (4 + k) × 10,260 + 12 × 45`.

The player runs two scanlines of boot code between power-on and the first
field (`BOOT_LINES`): it ends at the first WSYNC, which releases at line 2.
The rig and the editor advance the audio block through those lines.

[`a2600_music_l2`](../../../crates/top-core/tests/a2600_music_l2.rs) boots
the exported cartridge on the standalone core for NTSC and PAL and compares
every strobe tick with the compiler's EventLog, with a budget of 0 reference
ticks. It then replays the captured trace through a fresh `TiaRig` from
power-on and compares every 48 kHz frame with the core's PCM. The L2 test
runs a single bank. The banked path is covered by the reader in
`rom::a2600::read_fields`, which follows the player's stream through the jump
records. Physical timing and real cartridge boards remain
[U-3131](../../unknowns/U-3131-tia-driver-boot-alignment.md) and
[U-3132](../../unknowns/U-3132-tia-driver-hardware.md).

## Neo Geo Pocket shared-RAM image

`top-music export song.topsong --rom out.ngpm` for an `ngp` song writes a
shared-RAM image container: a 16-byte `NGPM` v1 header, the 0BSD licence
notice, and the Z80 image (the 96-byte [authored Z80 player](../../../firmware/ngp-sound/player.s)
followed by the compressed field stream). The Z80 image fits in
`top_ngp::sound::EXPORT_RAM` (`$0FE0` bytes), leaving `$0FE0`/`$0FE1` for
the main-CPU service handoff and `$0FE2`–`$0FFF` for the Z80 stack.

The player writes T6W28 ports directly at `$4000` (right) and `$4001`
(left). For direct DAC writes (`$A2` right, `$A3` left) and source
selection (`$B8`), which are not on the Z80 bus, the player stores the
service tag at `$0FE0` and value at `$0FE1`, then writes `$C000` to raise
INT5 for the main CPU. `rom::ngp::read_stream` and `rom::ngp::read_fields`
verify the header, 0BSD notice, patched stream-base immediates and stream
records, and the round-trip test checks 48 kHz stereo PCM parity through
`NgpRig`. The player's wait loop is a pad between records and is not
cycle-locked to the 204,968-tick driver field; board qualification is
deferred.

## Game Boy standalone cartridge

`top-music export song.topsong --rom out.gb` for a `gb` song writes a
standalone `.gb` cartridge image (32 KiB ROM-only `$00` when the stream
fits in one 16 KiB ROMX bank, or 64–512 KiB MBC1 `$01` up to 31
switchable data banks, staying below MBC1's bank `$20` remapping quirk).
Bank 0 carries the VBlank ISR (`reti` at `$0040`), entry stub (`$0100`),
zeroed homebrew logo region (`$0104–$0133`, no vendor logo bytes),
15-byte title (`$0134–$0142`), CGB flag (`$0143`: `$80` for `gb-cgb-v1`,
`$00` for `gb-dmg-v1`), standard `$014D` header complement and
`$014E–$014F` 16-bit global checksums, the 77-byte authored 0BSD SM83
player (`$0150`, assembled and verified with RGBDS 1.0.4), and the 0BSD
licence notice (`$0200`).

The player enables VBlank interrupts (`IE = $01`) and `halt`-paces each
field in ROMX (`$4000..$7FFF`), writing `(reg, value)` pairs directly via
`ldh [c], a` to `$FF10–$FF3F`, compressing idle runs (`$81–$FD`, up to 125
fields), crossing banks or looping via 4-byte `JUMP` (`$FE`, bank, addr),
and terminating one-shot songs at `STOP` (`$FF`). `rom::gb::read_stream`
and `rom::gb::read_fields` verify the shell, checksums, player bytes and
stream records.

## Boot and delivery matrix

| Target | Delivery and qualification |
|---|---|
| MD / Genesis, M14-10 | Standalone cart with authored vectors, cartridge header, checksum and startup. When the hardware version nibble requires TMSS, perform the aligned unlock before touching the VDP. Verify boot and L2 with the headless ROM. [MD TMSS interface](../../../crates/top-core/src/md/board.rs) |
| MD, M14-11 | Homebrew package under the preceding host contract. |
| SMS / GG / SG-1000, M14-12 | Native Z80 cartridge with Sega headers for SMS/GG, linear SG-1000 data and Sega-mapper banking for larger SMS/GG scores. |
| Mega CD, M14-13 | Mode 1 cart boots its authored sub-CPU program and plays RF5C164 PCM. Mode 2 disc export is excluded because it would require Sega security bytes. [Sega CD technical bulletin](https://segaretro.org/images/2/2e/Sega-CD_Technical_Bulletins.pdf#page=73) |
| 32X, M14-13 | Homebrew package. Standalone stock-cart boot depends on [U-0052](../../unknowns/U-0052-x32-cartridge-header-mars-check.md). |
| Neo Geo CD, M14-14 | Package with a Z80 player and a 68k loader for program and PCM RAM. Standalone disc acceptance is tracked in [U-0922](../../unknowns/U-0922-ngcd-music-disc-boot.md). |
| Atari 2600, M-A26 phase 7 | Standalone 4–32 KiB cartridge (F8, F6 or F4) with an authored 6502 player that owns the picture. The single-bank cartridge is qualified headless on the standalone core; banked layouts are not yet ([U-3131](../../unknowns/U-3131-tia-driver-boot-alignment.md), [U-3132](../../unknowns/U-3132-tia-driver-hardware.md)). |
| Atari 7800 POKEY and TIA, issue #814 | Not a cartridge: a per-frame register stream and a relocatable 0BSD replay routine (`firmware/a7800-sound/replay.s`) that a 7800 program links and calls once per frame, 67 + 29p + 28t CPU cycles for p POKEY and t TIA writes. The same routine assembles for a 5200 or XEGS POKEY. Checked by a stream reader and a cycle count of the listing; not yet run on the 7800 core. |
| Neo Geo Pocket, M-NGP (#313) | Shared-RAM image (`NGPM` v1 container) with an authored 0BSD Z80 player driving T6W28 `$4000`/`$4001` and main-CPU INT5 handoff for `$A2`/`$A3`/`$B8`. Qualified by stream round-trip and `NgpRig` PCM parity; board timing qualification is deferred. |
| Game Boy, M-GB (#802) | Standalone 32 KiB ROM-only (`$00`) or 64–512 KiB MBC1 (`$01`) `.gb` cartridge with an authored 0BSD 77-byte VBlank-paced SM83 player, zero vendor logo bytes, and standard `$014D`/`$014E–$014F` checksums. Qualified by stream round-trip, RGBDS verification and `GbRig` 48 kHz rendering. |

## L2 acceptance

[`md_music_l2`](../../../crates/top-core/tests/md_music_l2.rs) builds a ROM
for authored plain and DAC songs in each region. It boots an early NTSC
board and a PAL version-1 board with TMSS locked and the cartridge
mapped. The dense song reaches the NTSC DAC companion limit. The dense
DAC song and the plain banked song both cross a ROM bank. The looping
fixtures compare three passes through the loop body.

Capture YM and PSG device effects in `top-core` with `TableKind::Exact`.
The first `$1FF0` effect is the song epoch and observed markers delimit
half-open ticks. Compare every tick with the compiler's EventLog in
order. The expected time is the song epoch plus the nominal EventLog time
with the full field length, including the structural VBlank DAC gap.
Enforce the idle feasibility limits of 45 MCLK per plain strobe and 30
MCLK per DAC strobe, including marker drift. The sole pre-epoch strobe is
the DAC setup latch selection when applicable. All the per-slot `$2A`
restores are already in the EventLog. Clock maintenance adds no port
writes. Verify the exact stop sequence after the final marker of
one-shot exports.

For the PCM comparison, replay the captured song strobes at `effect
edge − song epoch` in reference ticks, with the verified DAC setup
selection placed at time zero as in the compiler. Replay through a fresh
SoundRig in the song's region with the Reference projection, the same
power-on YM/PSG state, front-end history and sample frame zero as the
editor. Preserve all measured intra-song timing. Compare every 48 kHz
stereo frame up to the exclusive nominal end of the editor's render with the same
loop count. This tests the captured song from the canonical editor phase.
Direct capture of the console's boot-to-song PCM uses the running
console's chip and sample-grid phases. RawSlots and CompleteFrames are
covered by
[`old_files_retain_raw_or_complete_frame_gain_across_resaves`](../../../crates/top-core/tests/file_replay.rs).
See [U-0924](../../unknowns/U-0924-topsound-standalone-active-display.md)
for hardware qualification.


## Mega CD Mode 1 cartridge

The cartridge requires an attached Mega CD and the user's matching BIOS at
run time. Its 0BSD startup checks the Mode 1 BIOS mapping, requests the Sub bus
and copies the authored Sub program, wave data and score records into PRG-RAM
bank 0. No Sega BIOS or disc security bytes are embedded. The export checks
the 128 KiB upload capacity and the MD cartridge's linear addressing limit.

The Main 68000 toggles the communication flag on VBlank while the ordinary
Z80 stream supplies the MD writes. Each Sub field starts at the flag change.
The Sub player initializes wave RAM while all voices are off and dispatches
the scheduled register writes from big-endian field packets. The field count
is a 16-bit word followed by register-offset/value byte pairs and a 32-bit
next packet address. Count $FFFF mutes the channels and ends a one-shot.
The PCM clock continues through field boundaries. Physical field skew is
tracked in [U-0926](../../unknowns/U-0926-topsound-mode1-field-sync.md).

## 32X homebrew package

The export adds a stereo PWM blob and authored SH-2 and Main 68000 routines
to the existing MD package. A host that has initialized its adapter starts
the master player from SDRAM and signals it over COMM. The player supplies one
pair of widths per hardware period and waits for FIFO room on the master.
At one-shot completion it parks the output at the idle duty width. The package
describes the memory, startup and playback contract in
[its host notes](../../../firmware/md-sound/32x/host.md).
Standalone 32X cartridge boot remains gated by
[U-0052](../../unknowns/U-0052-x32-cartridge-header-mars-check.md).
