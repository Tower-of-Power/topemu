# M6 C2 fixture for 32X CD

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
[the composition spec §4](../../docs/specs/32xcd/system.md#4-firmware-handoff).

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

The C2 checks are build-time checks. The milestones are for the composed
machine tests in C3 and C7a. Polling loops leave the current stage visible
for a future harness to apply a completion deadline.
