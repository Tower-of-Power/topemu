# M6 fixtures for 32X CD

Build into a private, empty directory with Python 3 and GNU Binutils 2.44
for `m68k-elf` and big-endian `sh-elf`. The two assembler prefixes match
[the 32X fixture](../x32/build.sh). Use
[the SDK build script](../../tools/build-x32-binutils.sh) if needed.

```sh
sdk="${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}"
out=$(mktemp -d)
CROSS="$sdk/bin/m68k-elf-" SH_CROSS="$sdk/bin/sh-elf-" testroms/32xcd/build.sh "$out"
```

The build produces a raw Mode 1 BIN/CUE, a Mode 1 boot cartridge, and four
firmware doubles. It uses [the Mega CD sector encoder](../mcd/disc.py) for
MSF, EDC and ECC. The build checks [SHA1SUMS](SHA1SUMS) and runs
[check.py](check.py) on the generated files. The checker reads the raw
sectors and the cart, checks the [offset manifest](offsets.json), and
computes the stream checksum directly from the assembled SP data. Build
into two empty directories and compare the files to check reproducibility.
Delete the output directories after use. This directory follows the
source-and-hash convention of the existing Mega CD and 32X fixtures.

## Pure-disc boot

Use `pure-disc.cue` with an empty 32X slot and the four images in
`doubles/`. The CD firmware double uploads its Sub bootstrap into PRG RAM.
The bootstrap plays from the start of the track and reads LBAs 4–7
through the CDC Sub host port. LBA 4 is the IP, LBA 5 is the SP and LBAs
6–7 contain both SH programs and their vector tables. The bootstrap
returns Word RAM, signals Main, and jumps to the loaded SP. Main copies
the IP to work RAM and enters it.

The IP detects MARS, brings up the adapter with FM=0, and stages the six
longwords at draw-page offset `$18` and the payload at `$38`. It releases
RES and publishes `_CD_`. The master ROM double takes FM and copies
the staged payload into SDRAM. The slave double records that it saw
`_CD_` in a spare COMM word so the master can safely replace the token
at any scheduling cadence. Each double installs its VBR and publishes
its ready token before entering its program. This path starts from cold
SDRAM and uses the handoff in
[the composition spec §4](../../crates/top-core/src/x32cd/mod.rs note 8).

The firmware doubles have the catalog image sizes, with a fixture-only ABI.
The CD double knows the fixed sector layout. The SH doubles handle the
fixture's aligned payload and cartridge header. The disc has a zeroed
security area. Stock BIOS acceptance is a separate local test with its
own firmware and media hashes.

## Mode 1 cart boot

Use `mode1.32x` as the boot cartridge with the CD unit attached and the
same doubles. The authored disc can be inserted as the paired medium.
The cartridge copies its Main routine to work RAM to survive ADEN and RV.
It checks the CD BIOS marker at `$400200` and granted PRG RAM at
`$427FF0` before ADEN, after ADEN and with RV=1. It uploads the same SP
to `$426000` and uses Word RAM at `$600000`. The gate stays at
`$A12000`. The SH doubles take the CART=0 path and read their payload
from the cartridge. This boot uses no `_CD_` token.

Run the paired fixture through the core's Mode 1 constructor in Exact and Play.
It checks the cartridge boot, both SH sentinels, the relocated Word RAM stream,
and the checksum in Main RAM and SH SDRAM.

The C7a review measured **357.23 million instructions per field** for the C2
Mode 1 fixture in Play and **348.02 million** for pure disc boot in Play
(reference 867).

```sh
TOP_32XCD_FIXTURE_DIR="$out" cargo test -p top-core --lib \
    mode1_cart_handoff_and_checksum -- --ignored --nocapture
```

## Expected milestones

| Location | Value or sequence |
|---|---|
| COMM `$A15120`, `$A15124` | Pure disc publishes `_CD_` at the first address. Both modes observe `M_OK` and `S_OK`, then clear the fields |
| SH SDRAM `$26002000`, `$26002004` | `MAST`, `SLAV` |
| SH SDRAM `$26002008`, `$2600200C` | Master and slave VBR `$06000000`, `$06000400` |
| CD command/status 0 | Main publishes `$1234` and grants Word RAM. Sub writes the sequence, returns ownership and echoes `$1234` |
| SH SDRAM `$26002100–$2600213F` | 32 big-endian words from `$8123` through `$A042` in steps of `$0101` |
| SH SDRAM `$26002010`, Main RAM `$FF000C` | Rolling checksum `$13E7A550` after DMA channel 0 reaches TE |
| Main RAM `$FF0004`, `$FF0008` | Retained ready tokens `M_OK`, `S_OK` |
| Main RAM `$FF0010`, `$FF0012` (pure disc) | `$5256` at each TB #33 checkpoint |
| Main RAM `$FF0000` | `IP  ` while running, then `PASS` on success or `FAIL` on an explicit check failure |

Main pumps four words per FULL check at `$A15112`. The master alone arms
DREQ0 DMA and sums the words after the last store. Main waits separately
for producer and consumer completion. The transfer uses CPU reads from
Word RAM, outside the capture DMA operation covered by TB #13.
After the pure-disc checksum, Main sets RV before the authored backup
entry and again before jumping to the authored panel entry. Both entries
record RV for TB #33. The panel double marks completion.

## Exact and Play handoff and streaming tests

After building the fixture, run the internal combined machine from cold
power with the authored doubles and an empty slot.

```sh
TOP_32XCD_FIXTURE_DIR="$out" cargo test -p top-core --lib \
    pure_disc_handoff_and_sh_sentinels -- --ignored --nocapture
```

The Exact test checks the image hashes, observes Main writing `_CD_` to COMM
and checks both SH sentinels, the two VBRs and the retained ready tokens
within 90 NTSC fields. It follows each of the 32 words from the Main
read through the FIFO push, DMAC pop and SDRAM write, checks producer
count zero, both checksum copies, the RV checkpoints and `PASS`. It
then replays the stream with Slot and portable File restores around the
transfer and DREQ edges and compares the event sequence and final state hash.

Play checks the same images and handoff through the slave’s `SC`
acknowledgement of `_CD_`, both SH sentinels, the retained tokens and
the two VBRs. It checks the 32 destination words, FIFO drain, checksum
`0x13E7A550` and `PASS`, then repeats the final field from a Slot.
It also restores portable Files at line boundaries with DREQ armed and
after the producer finishes, checking the same final state hash.

## Headless A/V replay and measurement

```sh
cargo run --release -p top-run -- --32xcd "$out/pure-disc.cue" 20 \
    --c2-firmware \
    --cd-bios "$out/doubles/cd-bios.bin" \
    --x32-m68k "$out/doubles/x32-vectors.bin" \
    --x32-master "$out/doubles/sh-master.bin" \
    --x32-slave "$out/doubles/sh-slave.bin" \
    --profile exact --range 13:20 --expect-dreq-bytes 64 --measure
```

Play is the default. Use `--profile exact` to run the serial baseline.
The runner's `--c2-firmware` flag opts into the three authored adapter doubles.
The runner replays from a saved power-on cut and checks the same field
cuts, states, native layers, composite, PCM and guest work before opening
PMU counters. The half-open range selects which fields to report and
measure. Earlier fields still run from power-on. With `--measure`, the
runner compares host retired user instructions for the same fields with
layered A/V, composite video and PCM, and capture off.
On Play, `--profile-groups` adds a separate layered pass with exclusive
retired user instructions for Mega Drive, each SH-2, Sub CPU, CD devices,
coordination, 32X devices, and output. It includes the combined SH-2 count
and checks the same cuts, state hashes, A/V digests, and SH retirements.
The partial power-on field reports sample count and `-` for A/V digests.
The DREQ expectation requires at least 64 bytes by the final cut and
reports the last decoded LBA if the transfer falls short.

An optional `--inputs FILE` records commands by zero-based field number.
`1 pad 1 0x10` applies a button mask to port 1 at the opening of field 1.
`1 cut 4000000` splits that field at absolute MD tick 4,000,000 while
retaining both parts of the A/V capture. An ordered M3U can use `1 swap 1`
to eject, select its second member, and close the tray at the start of
field 1. Lines may contain comments starting with `#`.

## C9a paged RAM cartridge boot stack

`pcb-boot-stack.cue` shares the CD firmware double and the authored sector
loader with C2. Its IP copies a position-independent 68000 routine from the
CD-loaded sector into page 7 of the mounted 16MB-PCB-CD32X board and calls it.
The two PCB SH doubles test CART_IN, wait on external reads while Main holds
RV, and attempt stores through the cached and cache-through address ranges.
Main checks both returned words and the intact SRAM before marking `PASS`.
The original C2 files and their hashes remain the same.

```sh
TOP_32XCD_FIXTURE_DIR="$out" cargo test -p top-core --lib \
    pcb_boot_stack -- --ignored --nocapture
```

After `PASS`, the IP increments a word at offset `$80` in physical PCB
page 7 once per VBlank. On Linux the runtime test measures retired user
instructions in Play with PCM capture and video output disabled. It counts
actual atomic battery replacements, excludes boot and the first flush, then runs
400 fields on a virtual clock and verifies two periodic writes and one
final write on close.

```sh
TOP_32XCD_FIXTURE_DIR="$out" cargo test --release -p top-runtime --lib \
    pcb_battery_write_each_field -- --ignored --nocapture
```

## C4.2 differential

The build also creates seven subdirectories with separate IP, SP and SH
program variants. Each uses the four original firmware doubles. The
original disc and Mode 1 cart retain their C2 hashes.

* `same` places Sub publication and Main's successful poll on one line.
* `blocked` issues the first Sub write before Main grants the bank.
* `hold` starts a 512-word VDP DMA before Main polls.
* `line` puts the command on a Tower line boundary.
* `early`, `tie` and `late` shift the first poll across a gate timer expiry
  on Tower's Sub clock grid.

For each of these discs, Main queues four words and signals COMM+12.
The master enables DMA and acknowledges TCR0 reaching 28. Only then can
Main refill the empty FIFO. After TE the master checksums the destination
and echoes its first word in COMM+12. Main compares that word with the
returned bank. The 14-clock control runs `same` with a test-only cadence
change.

### Fixture-only variant

`same_line_fixture_only` runs the `same` disc on fixed cuts in the normal
CI shards. It runs `build.sh "$out" --same-only` in a temporary directory
to assemble just the disc and its four firmware doubles with `TOP_X32_SDK`
(default `~/.local/opt/top-x32-binutils-2.44`). Missing assemblers fail CI
and print a skip locally. To reuse an existing build, set
`TOP_32XCD_FIXTURE_DIR` as below.

```sh
TOP_32XCD_FIXTURE_DIR="$out" cargo test -p top-core --lib same_line_fixture_only -- --nocapture
```

It checks the work attributed to each stage and that the same cuts with the
profiling hooks off reach the same state. The comparison with the
interpreter stays in `same_line_differential`.

### Reproduce the interpreter capture

Use Linux x86-64, GCC, Ninja, GDB with Python and the headless
`archived ares reference` checkout at `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`.
Build outside both repositories. Use an empty work directory with
enough space for debug symbols. The observer uses SysV entry registers
and needs the four sets of port and clock symbols to survive inlining
and link-time optimization. The commands below show the tested override
in the generated Ninja file.

```sh
export TMPDIR="$work"
cmake -S "$oracle" -B "$work/build" -G Ninja -DARES_CORES=md \
    -DARES_SKIP_DEPS=ON -DARES_BUILD_LOCAL=OFF -DCMAKE_BUILD_TYPE=RelWithDebInfo
sed -i '/^build ares\/CMakeFiles\/ares.dir\/md\/\(m32x\|mcd\|cpu\|system\)\//,+4s/-O2 -g -DNDEBUG -std=c++20 -flto=auto -fno-fat-lto-objects/-O1 -g -DNDEBUG -std=c++20 -fno-inline/' "$work/build/build.ninja"
ninja -C "$work/build" -j3 ares-mcpd
python3 -B testroms/32xcd/ares.py "$oracle" "$work/build/host/ares-mcpd" "$out"
(cd "$out" && sha256sum --check -) < testroms/32xcd/ares.sha256
TOP_32XCD_FIXTURE_DIR="$out" cargo test -p top-core --lib \
    same_line_differential -- --ignored --nocapture
```

The Python driver checks the revision and image manifest. It uses the
checkout's MCP client, installs the adapter doubles before guest
execution, and leaves a live SH breakpoint outside the fixture to force
the interpreter. The test verifies the hash of each local trace before
using its cuts and comparing all five word streams. Keep generated
media and traces out of Git. See the
[differential notes](../../docs/research/32xcd-differential.md) for the
line-end tie, clock units and attribution checks.
