# Mega Drive hardware test ROMs

These standalone cartridge probes run on a base Mega Drive or Genesis. They
repeat each measurement 31 times, show the results on screen, and save a
checksummed record to cartridge SRAM. Physical-console measurements can be
returned for the [hardware lab queue](../docs/unknowns/HARDWARE-LAB-QUEUE.md).

## Build and run

Use GNU Binutils for m68k and Python 3. The local Mars 32X toolchain ships
`m68k-elf-as`, `m68k-elf-ld`, and `m68k-elf-objcopy`. GNU Binutils 2.44 was
used for the initial build. If your distribution supplies GNU
`m68k-linux-gnu` Binutils, use `CROSS=m68k-linux-gnu-`. You can also configure
[GNU Binutils](https://www.gnu.org/software/binutils/) with
`--target=m68k-elf --disable-nls` and install to a directory of your choice.

```sh
make -C testroms
make -C testroms CROSS=/path/to/mars/m68k-elf/bin/m68k-elf- OUT=/tmp/top-e17/build
```

1. Copy the three 32 KiB `.bin` files to a flash cart with Mega Drive parallel
   SRAM support. Keep a separate save for each ROM. The declared geometry is
   32 KiB of odd-byte SRAM. Use that geometry if the cart requires manual
   configuration. For timing comparisons use the same flash cart and firmware
   on each console. Remove the 32X, if attached.
2. Boot the probe and wait for **SAVED TO SRAM**. **SRAM VERIFY FAILED** means
   the cartridge readback did not match. The on-screen timing rows are still
   available. Interpret **MIN**, **MED** and **MAX** as signed 16-bit hex. **N**
   is the valid sample count. **BASE** is the median already subtracted from
   those three statistics. **FLAG** and **AUX** describe the observations below.
3. Use your cart's normal save-flush procedure, then decode its SRAM export.
   The decoder detects packed and interleaved dumps. If needed, use
   `--layout compact`, `--layout odd`, or `--layout even`.

```sh
python3 tools/testrom_decode.py /path/to/refresh.srm --source hardware
```

Return the decoded JSON with the console model and board revision, video
standard, flash cart and firmware, and ROM SHA-256. Copy the on-screen rows
if you cannot export SRAM. The version register alone cannot identify an
arbiter or board revision. Use `--source emulator` for emulator runs. The source
field records operator-supplied provenance.

## Timing and SRAM format

All times are in normal H32 HV ticks (20 master clocks, or 20/7 68000 clocks).
The harness unfolds the H counter's `$94..$E8` hole, accounts for V incrementing
at H=`$85` before the H wrap, and starts each trial around reported V=`$20`.
A short variable delay samples different relative phases. Windows outside the
linear V range and negative elapsed times are rejected. The median of row 0
is subtracted from each later result. For an even number of valid samples the
lower median is used. The decoder also exposes raw timings and whether the
calibration row succeeded. The uncertainties include start/end quantization,
port access latency, and any probe-specific polling delay. The hardware
timing basis is the VDP H32 counter spec (`crates/top-vdp/src/lib.rs`)
(`hw-measured`) and the [bus spec](../crates/top-core/src/md/board.rs) (TMSS startup and
Z80 control, `official` at the canonical addresses).

The record begins at logical SRAM offset 1 (CPU address `$200003`). The writer
publishes the magic after writing the rest of the record and verifies it before
disabling SRAM. The declaration and mapper convention follow
[Plutiedev's ROM header reference](https://plutiedev.com/rom-header) and
[SRAM notes](https://plutiedev.com/saving-sram).

| Region | Schema 1 fields in order, all big-endian |
|---|---|
| 16-byte header | ASCII `TOPR`, schema byte, raw console version byte, ROM ID u16, test ID u16, total record bytes u16, row count u16, checksum u16 |
| 16-byte row | row ID u16, valid samples u16, adjusted min/median/max i16, baseline median u16, flags u16, auxiliary sample count u16 |

The checksum is the sum of all record bytes except the two checksum bytes,
modulo 65536. A row with zero valid samples has no timing statistics.
Flags are ORed across trials. `01` is an invalid timing window or a Z80
mailbox timeout, `02` is an unexpected initial or control state,
and `08` is a missing VDP status edge within the poll bound. Those flags
exclude the affected trials. `04` records the probe-specific observation
counted in **AUX**. The remaining defined flags are specific to the VDP probe.

## Refresh on 68000 ROM and work RAM (`refresh.bin`, ROM 1, test 5)

[U-0005](../docs/unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md) asks which
transfers pay cartridge and work RAM refresh waits. Three bodies execute
from work RAM with identical nominal 8-clock instructions. Row 1 executes
256 register-only shifts. Rows 2 and 3 execute the same 256 word reads, from
a fixed cartridge address and a fixed work RAM address respectively. The
Z80 is parked and DMA is disabled. The [68000 MOVE and shift timing spec](../crates/top-m68000/src/lib.rs)
gives the nominal clocks (`official`). The [bus refresh spec](../crates/top-core/src/md/board.rs)
describes the candidate penalty profiles.

- With no data-dependent waits, rows 2 and 3 should each be near row 1.
  The nominal instruction body is 2,048 CPU clocks, about 717 HV ticks.
- If each 128-CPU-clock cart refresh catch adds 2 CPU clocks to the
  next eligible read, row 2 should gain roughly 11–12 ticks over row 1
  over about 16 events. An expiring collision window can give a smaller
  or phase-dependent gain.
- If RAM refresh adds waits on data reads as well as on instruction fetches,
  row 3 can differ from row 1. For scale, a hypothetical 120-CPU-clock period
  with up to 3 CPU clocks per event allows roughly 0–18 ticks of total added
  time over the body. The 120-clock period is a hypothesis.
  Fetch stalls common to both rows can cancel. A null difference therefore
  leaves RAM refresh unresolved.

This settles which gross data-access costs are visible on the tested board
and cart. Pin-phase and DMA interaction remain open.

## Z80 bank-window read cost (`z80-bank.bin`, ROM 2, test 5)

[U-0005](../docs/unknowns/U-0005-md-bus-arbiter-waits-refresh-dma.md) also asks
how much time a bank-window read adds. The 68000 times a Z80 launch and polls
a work RAM completion byte. The Z80 program executes zero reads (row 0),
128 identical `LD A,(HL)` from local Z80 RAM (row 1), or 128 from cartridge
ROM through bank zero (row 2). All three share the same launch and finish
sequence. The finish path changes the bank and writes the completion byte
once. See the [Z80 timing and bridge spec](../crates/top-z80/src/lib.rs) for the
instruction time and candidate averages.

- Local reads cost 7 Z80 clocks each, or 672 HV ticks for the burst after
  subtracting row 0 (`official` instruction timing and clock dividers).
- If there is no added bank wait, row 2 should be near row 1. An average
  added 2, 3, or 4 Z80 clocks predicts a row-2 minus row-1 median of 192,
  288, or 384 HV ticks respectively. The +3 T model is `consensus` as an
  average. Cart refresh and arbitration can alter the measured difference.
- Compare the ranges as well as the medians. The 68000 polls throughout,
  so the finish observation includes polling quantization and the banked
  case can contend with the observer. The result bounds the Z80's effective
  cost on this workload. The 68000's own stall cost and the individual
  effect edge in [U-0120](../docs/unknowns/U-0120-all-bus-effect-edge.md)
  require a different measurement.

## VDP blank status and display toggles (`vdp-blank.bin`, ROM 3, test 1)

U-0001 asks whether
status bit 3 is forced by display disable, and whether any delay applies
during mid-line toggles. All samples are in the active vertical range
with DMA off. Row 1 samples the enabled control. Row 2 times a disable
until bit 3 sets. Rows 3 and 4 start with an empty FIFO or queue four VRAM
words while rendering, then issue back-to-back display-off and display-on
commands. Both enable rows time from just before that pair until the first
status read that sees bit 3 clear. Row 5 checks steady display-off status
across repeated active lines.

- Under a VBlank-only status rule, row 2 should find **0 of 31** rising
  edges and row 5 should find **0 of 31** set samples. Under the forced-blank
  rule both should give **31 of 31**, barring rejected trials.
- For immediate enable, predict **0 extra polls** for the loaded case
  versus the empty case. With a pending FIFO on the first status read,
  bit 3 should already be clear (flag `20`). The two medians should agree
  within timing jitter.
- For enable deferred until FIFO empty, predict **at least 1 extra poll**
  in any trial where the first status read finds the FIFO still pending
  (flag `10` for pending and bit 3 still set). A repeated poll after the
  first uses 28 nominal CPU clocks, about 10 HV ticks per iteration. The
  first-to-second poll also includes the FIFO classification overhead.
  **AUX** counts trials where the first post-enable status read saw pending
  FIFO words. If **AUX** is zero, the loaded case cannot distinguish the
  two rules.

The steady-state rule and the competing mid-line models are documented in
the VDP status spec (`crates/top-vdp/src/lib.rs`) (`consensus`
for steady state, `unknown` for the exact mid-line effects).

## Game-like performance workloads (ROM 4, test 1)

These 32 KiB cartridges run continuously on an early board without TMSS.
Build from the repository root with GNU m68k Binutils 2.44 and the Mars
toolchain's SjASM 0.39j. The two manifests pin the build inputs and the
finished, header-checksummed cartridges.

```sh
export TOP_MD_TESTROM_DIR=/tmp/top-game-roms
make -C testroms CROSS=/opt/toolchains/mars/m68k-elf/bin/m68k-elf- OUT="$TOP_MD_TESTROM_DIR" game-workloads
sha256sum -c corpus/testroms/game-source.sha256
(cd "$TOP_MD_TESTROM_DIR" && sha256sum -c -) < corpus/testroms/game.sha256
cargo test --release -p top-core --test cartridge_machine game_workloads -- --ignored
cargo build --release -p md-bench
tools/md-profile.py game --seconds 3
```

| Bench name | Video | Sprite list | DMA |
|---|---|---|---|
| `game` | NTSC H40 | 80, in four bands of 20 | VBlank SAT upload, 256-byte fill and 256-byte copy each field |
| `game-nosram` (profiler only) | NTSC H40 | same | same, with the save-RAM declaration cleared |
| `dma` | NTSC H40 | same | same VBlank work, plus repeated 128-word cartridge uploads during the rest of the field |
| `game-h32` | NTSC H32 | 64, in four bands of 16 | same VBlank work, scaled SAT |
| `game-pal` | PAL H40 | 80 | same VBlank work, on the PAL board and clock |

Each sprite covers 2 × 4 tiles. Every eighth active line the raster
handler updates both plane scroll words and the window split. VBlank
alternates complete SATs, polls both pad TH phases, fills VRAM with the
field's pattern, then copies that region. The Z80 walks a 256-byte
cartridge sample page, sends each byte to the DAC, and updates the FM
and PSG pitches every 32 samples. The main processor updates a
fixed-point scroll phase between interrupts in the three game variants.

On field eight each cartridge attempts to write one checksummed E1.7 SRAM row.
The `game-nosram` control changes only header bytes `$1B0–$1BB`, so it
runs the same guest code but has no save device to record the result.
Decode it with `tools/testrom_decode.py` as above. Row ID 0 with flags
0 means all checks passed. Flag 2 means the row ID is the first failing
check. IDs 1–3 check SAT Y, an interior fill word, and an interior copy
word. ID 4 checks that H-INT ran, ID 5 checks the Z80's banked-sample
mailbox, and ID 6 checks the two pad TH levels. The DMA variant also
checks its extra upload destination (ID 7). The row contains no timing
samples. The host test also checks continuing bank reads, DAC/FM/PSG
writes, sprite DMA and the additional bursts after the record is saved.

## Flamewing 68000 BCD verifier

Run the hash-pinned private cartridge on the headless early NTSC Mega Drive:

```sh
TOP_CORPUS_DIR=/path/to/tower-of-power cargo test --release -p top-core --test flamewing_bcd -- --ignored
```

The ROM reported zero value errors and zero flag errors for ABCD (262,144
tuples), SBCD (262,144) and NBCD (1,024). The test reads all three final
text rows from the work-RAM tile buffer. A ROM that stops before publishing
the report times out. The SHA-256 is in the [corpus manifest](../corpus/testroms/flamewing-bcd.sha256).

The author reports passes on a Model 1 and a Genesis 3 VA2. The upstream
repository, releases and issue reports yielded no board run log for the exact
values. The cartridge expectations therefore carry `single-source` confidence.
The generated table also matched the [§5.3.3 equations](../crates/top-m68000/src/alu.rs)
across all 525,312 tuples. Those equations retain their independent `consensus`
rating. [Upstream verifier](https://github.com/flamewing/68k-bcd-verifier/tree/39a01be528b0744302bf1dc9b3463fc22a3fc45f)

## 32X synthetic boot (ROM 5, test 1)

Build the three firmware stand-ins, the cart, the work-RAM writer and the
two SH vector tables and payloads from the assembly and linker scripts in
`x32/`. The script requires GNU Binutils 2.44 for both targets and verifies
every output against its named SHA-256. Set `CROSS` and `SH_CROSS` to
override the `m68k-elf-` and `sh-elf-` prefixes.

```sh
export TOP_X32_FIXTURE_DIR="$(mktemp -d)"
testroms/x32/build.sh "$TOP_X32_FIXTURE_DIR"
cargo test -p top-core --lib boot_comm -- --ignored
cargo run -p top-run -- --32x "$TOP_X32_FIXTURE_DIR/md-cart.bin" 180000 \
  --synthetic-boot "$TOP_X32_FIXTURE_DIR"
rm -rf "$TOP_X32_FIXTURE_DIR"
```

At the synthetic cut ADEN and RES are set, RV and BK are clear, and both
SH CPUs have their reset-vector fetch pending. The 68000 has PC $FF1000,
SSP $FFFFFC, SR $2700 and the first two writer words prefetched. Each SH
stub sets its own VBR and jumps into SDRAM. Each payload writes a checksum
byte, then its signature word. The writer validates both, reads distinct
BK=1 and BK=0 sentinels, sets RV, checks the native cart and publishes the
32-byte E1.7 record at logical SRAM offset 1. Its one row reports two
verified signatures in AUX. Supplied-firmware security and copy/handshake
progress remains unverified (U-0052).

The edge checks use MD reference ticks. In the boot writer's third poll,
the slave's checksum grant is at 1491. Immediately before 1512 its byte
and the 68000's next grant are pending. At 1512 the checksum byte becomes
$85. The 68000 starts its COMM read (master 0, sequence 17) on that edge.
At cut 1513 its continuation and the resolver both retain the grant with
effect and main-bus end at 1596. The read samples at 1596. A second pair
of RAM entries starts at tick 1176 and places its byte write effect at
1512. Disjoint MD/SH writes leave A5 85. The declared ascending-rank tie
profile applies MD then SH, leaving 00 85. Reverse rank leaves 00 A5, pending U-0124. These edge
numbers describe this fixture and the emulator profile.

### Native MD session gate (F3a)

Assemble `full-machine`, `ordinary` and `game-workloads` into
`TOP_MD_TESTROM_DIR` with the toolchain above. Check 600 fields for each
workload against the direct core path, including irregular splits.

```sh
cargo test --release -p top-session parity_600_fields_per_workload -- --ignored --nocapture
cargo build --release -p md-bench
tools/md-profile.py full-field-sinks --seconds 3 --repeat 9
tools/md-profile.py full-session --seconds 3 --repeat 9
tools/md-profile.py h40-resolver --seconds 3 --repeat 9
tools/md-profile.py h32-resolver --seconds 3 --repeat 9
```

`full-field-sinks` and `full-session` use identical complete field ranges.
`full-field-sinks`
uses the same direct Play path and sinks as `full-sinks`.
`full-session` includes canonical digests with video delivery disabled.
`h40-resolver` and `h32-resolver` measure the presenter resolving a sealed
field with a populated synthetic table. `tools/md-bench-gate.py` enforces
3.0 M instructions per H40 field and 1.85 M per H32 field (Q48/Q64).
`game-field-sinks` and `game-session` are the same pair on the game
workload.


`frontend.s` is the original M-F1 application fixture. It changes the
backdrop in response to port 1 inputs and exports a reachable `sample_pad`
label. `tools/frontend-mf1.sh` assembles it into a temporary directory.

## Light-gun diagnostic

[`gun/`](gun/README.md) contains our authored 68000 Menacer/Justifier test ROM.
It displays raw port phases, buttons, latched/live HV, shot/reload counters and
an eight-hit trail. Build with `testroms/gun/build.sh /tmp/top-gun-rom`; run the
normal headless regression with `cargo test -p top-core --test gun_testrom`.

## NES (ca65)

Use [cc65 V2.19](https://github.com/cc65/cc65/releases/tag/V2.19) for the NES
test ROM toolchain. Build from the release tag in a scratch directory with
GNU Make and a C compiler. Confirm that `$HOME/.local/bin` is on PATH in
a clean login shell before linking the tools.

The V2.19 tag points to commit `555282497c3ecf8b313d87d5973093af19c35bd5`.
The installed tools report `V2.18 - Git 5552824` in their version banners.

```sh
git clone --depth 1 --branch V2.19 https://github.com/cc65/cc65.git cc65
prefix="$HOME/.local/opt/cc65-2.19"
make -C cc65 -j8 PREFIX="$prefix"
make -C cc65 install PREFIX="$prefix"
mkdir -p "$HOME/.local/bin"
for tool in ca65 ld65 cc65; do
    ln -s "$prefix/bin/$tool" "$HOME/.local/bin/$tool"
done
```

## Atari 5200 (ca65 + ld65)

Use the [cc65 V2.19 tools installed for NES](#nes-ca65) for future fixtures in
`testroms/a5200/`. Assemble with `ca65 -t atari5200` and link with
`ld65 -t atari5200`. Use a fixture-specific linker configuration (`ld65 -C`)
when the test needs a different cartridge layout. cc65 is a host build tool
for these ROMs and adds no linked dependency to TopEmu.

## Atari 8-bit computers (ca65 + ld65)

See [the Atari 8-bit fixture setup](a8/README.md) for assembling and linking
project-authored XEX fixtures into out-of-tree output.

## Atari 7800 (ca65 + ld65)

The [Atari 7800 cartridges](a7800/README.md) use the same cc65 tools and are
signed with [`tools/a7800_sign.py`](../tools/a7800_sign.py).

## PC Engine (ca65 + ld65)

The [PC Engine fixtures](pce/README.md) reuse the
[pinned cc65 installation](../docs/tools/CC65-LYNX.md) shared with Atari
Lynx. The fixture directory documents the HuCard mailbox, the CD boot record
skeleton, and the build and verification commands.

## ColecoVision (GNU Binutils)

Seven programs for the console board, among them one that measures the sound
chip's stall on a console (U-4001). See [coleco/README.md](coleco/README.md).

## SNES (ca65 + wla-spc700)

SNES fixtures in `testroms/snes/` use two pinned assemblers:

- **65C816 (`ca65` + `ld65`)**: reuses the [cc65 V2.19](#nes-ca65) toolchain
  (tag `V2.19`, commit `555282497c3ecf8b313d87d5973093af19c35bd5`, version banner
  `V2.18 - Git 5552824`) installed in `$HOME/.local/opt/cc65-2.19` and linked
  into `$HOME/.local/bin`.
- **SPC700 (`wla-spc700` + `wlalink`)**: pinned to
  [vhelin/wla-dx](https://github.com/vhelin/wla-dx) commit
  `a8880e7427b7ca5e58f1c780d9fce209dc8edc72` (GPL-2.0-or-later; source tarball
  SHA-256 `fdf5eedfcd61d2e8f67d96c0c69439efc3d82ce2a4d03063612c333515f81795`,
  banners `wla-spc700 v10.9a` and `wlalink v5.25a`). It is a build-time tool
  for fixtures and is never linked into TopEmu.

Install the pinned SPC700 tools with [`tools/build-wla-dx.sh`](../tools/build-wla-dx.sh):

```sh
tools/build-wla-dx.sh
ln -sfn "$HOME/.local/opt/top-wla-dx-a8880e7/bin/wla-spc700" "$HOME/.local/bin/wla-spc700"
```

### `wlalink` coexistence and precedence

`wla-spc700` v10.9a emits `"WLAo"` object files that require its matching
`wlalink` v5.25a. Older WLA-DX installs on `PATH` (for example `wla-z80` v10.1
paired with `$HOME/.local/bin/wlalink` v5.16) cannot link `"WLAo"` objects and
must not be overwritten.

Accordingly, do **not** symlink `wlalink` into `$HOME/.local/bin/wlalink` if an
older `wla-z80`/`wlalink` pair is already installed there. `testroms/snes/Makefile`
resolves `WLA_DX_PREFIX` (`$TOP_SNES_WLA_DX`, defaulting to
`$HOME/.local/opt/top-wla-dx-a8880e7`) and automatically picks both
`$WLA_DX_PREFIX/bin/wla-spc700` and `$WLA_DX_PREFIX/bin/wlalink` when present,
falling back to `wla-spc700` and `wlalink` on `PATH` otherwise. Explicit Make
overrides (`CA65=...`, `LD65=...`, `WLA_SPC700=...`, `WLALINK=...`) always take
precedence, and a missing tool exits non-zero with a clear diagnostic rather
than silently skipping the build.

### Templates and WRAM result mailbox

Build both LoROM and HiROM templates (and their embedded SPC700 payload) into an
out-of-tree scratch directory:

```sh
make -C testroms snes OUT="$HOME/.cache/topemu-scratch/snes-out"
# or directly:
make -C testroms/snes OUT="$HOME/.cache/topemu-scratch/snes-out"
```

- `lorom_template.sfc` (`lorom.cfg`, `lorom_template.s`): 32 KiB SlowROM LoROM
  (map mode `$20`, ROM size `$05`, extended header at `$7FB0`–`$7FDF`, vectors
  at `$7FE0`–`$7FFF`).
- `hirom_template.sfc` (`hirom.cfg`, `hirom_template.s`): 64 KiB SlowROM HiROM
  (map mode `$21`, ROM size `$06`, Bank `$C0` probe sentinel at `$C0:0000`,
  extended header at `$FFB0`–`$FFDF`, vectors at `$FFE0`–`$FFFF`).
- `spc_echo.bin` (`spc_echo.s`): flat SPC700 binary linked with `wlalink -b`,
  embedded via `.incbin`, uploaded to ARAM `$0200` over the standard S-SMP IPL
  protocol (`$2140`–`$2143`), and executed from `$0200`.
- `fix_checksum.py`: deterministically patches the 16-bit SNES header checksum
  and complement after linking.

Both templates write their results to a 16-byte WRAM mailbox at `$7E:0100`
(mirrored at `$00:0100`) so headless tests can inspect pass/fail results without
the PPU. Byte 0 of the magic signature (`'T'`) is written last after every
payload field is populated.

| Offset | Size | Field | Expected value |
|---|---|---|---|
| `+$00` | 4 B | ASCII magic | `"TOPS"` (`$54 $4F $50 $53`, `'T'` written last) |
| `+$04` | 1 B | Mailbox schema version | `$01` |
| `+$05` | 1 B | Cartridge map mode | `$20` (LoROM) or `$21` (HiROM) |
| `+$06` | 1 B | Status code | `$00` (pass) |
| `+$07` | 1 B | Reserved | `$00` |
| `+$08` | 1 B | 65C816 arithmetic check (`$17 + $2B`) | `$42` |
| `+$09` | 1 B | SPC700 handshake echo (`APUIO0` / `$2140`) | `$A5` |
| `+$0A` | 1 B | SPC700 computed payload (`APUIO1` / `$2141`, `$17 + $43`) | `$5A` |
| `+$0B` | 1 B | Map-specific probe | `$00` (LoROM) or `$C0` (HiROM `$C0:0000`) |
| `+$0C` | 2 B | Uploaded SPC700 blob length (LE) | `sizeof(spc_echo.bin)` (`$0011`) |
| `+$0E` | 2 B | SPC700 ARAM load/entry address (LE) | `$0200` |

## Game Boy Advance (GNU Binutils for `arm-none-eabi`)

GBA fixtures and project firmware use the pinned GNU Binutils 2.44 for
`arm-none-eabi`. The script checks the source archive's SHA-256, builds the
assembler, linker and binary utilities, and installs them under
`${TOPEMU_GBA_CACHE:-$HOME/.cache/topemu/gba}/binutils-2.44`. It needs a host C
compiler, `make`, `curl` and `xz`. `TOPEMU_GBA_JOBS` limits the parallel jobs.

```sh
tools/build-gba-binutils.sh
```

[`gba/smoke.s`](gba/smoke.s) checks the install with ARM code that switches to
Thumb. Run these commands from the repository root. The output goes to a new
directory outside the tree.

```sh
CROSS="${TOPEMU_GBA_CACHE:-$HOME/.cache/topemu/gba}/binutils-2.44/bin/arm-none-eabi-"
out=$(mktemp -d)
"${CROSS}as" -mcpu=arm7tdmi -mthumb-interwork -o "$out/smoke.o" testroms/gba/smoke.s
"${CROSS}ld" -Ttext=0x08000000 -o "$out/smoke.elf" "$out/smoke.o"
"${CROSS}objcopy" -O binary "$out/smoke.elf" "$out/smoke.bin"
"${CROSS}objdump" -d "$out/smoke.elf"
```
