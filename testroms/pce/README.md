<!-- SPDX-License-Identifier: MPL-2.0 -->
# PC Engine test ROMs

The fixture gate provisions [cc65 V2.19 at `5552824`](../../docs/tools/CC65-LYNX.md)
with `tools/build-cc65.sh`. Its binaries report `V2.18 - Git 5552824`.
From the repository root, a gate with an external scratch directory can run
the following commands with GNU Make 4.3 or later and Python 3.

```sh
tools/build-cc65.sh "$scratch/cc65"
make -C testroms/pce TOP_PCE_CC65="$scratch/cc65" OUT="$scratch/pce"
make -C testroms/pce TOP_PCE_CC65="$scratch/cc65" OUT="$scratch/pce" check
```

For local builds, `make -C testroms/pce` defaults to the same install prefix
as Lynx (including `TOP_LYNX_CC65` if set). `TOP_PCE_CC65` takes precedence
for PCE fixtures. `OUT` defaults to `$HOME/.cache/topemu-scratch/pce-fixtures`
and must be outside the repository.

| Output | Layout |
| --- | --- |
| `mailbox.pce` | Headerless 8 KiB HuCard with reset entry at `$E005` and reset vector at image offset `$1FFE` |
| `cd-boot.bin` | Three cooked 2048-byte data sectors with a project-authored boot record and executable payload |
| `mailbox.pce.dbg`, `cd-boot.bin.dbg` | ld65 debug symbols and source-line spans for the corresponding image |

Each fixture has one `.s` file and includes `mailbox.inc`. Use `hucard.cfg`
for single-bank HuCards and `cd.cfg` for the three-sector CD layout. The
assembly uses `ca65 -g` and the link emits `ld65 --dbgfile` sidecars for
debugger work. Generated images and debug files stay outside Git.

`make oracle` assembles the mailbox HuCard and two HuC6280 probes,
`cpu-oracle.pce` and `irq-oracle.pce`. Their source, capture recipe,
and text goldens are for CPU and I/O comparisons. The additional fixtures
publish result bytes `44` and `45` respectively. See the
[headless oracle guide](../../docs/tools/PCE-MESEN-ORACLE.md).

## Result mailbox

The programs map work RAM bank `$F8` into MPR1. The mailbox starts at
logical address `$2200` (physical `$1F0200`). The leading byte is cleared
before the write and published last. On completion, bytes `$2200` through
`$2204` are `54 4F 50 01 42` for HuCard or `54 4F 50 01 43` for CD
(`TOP`, protocol version 1, fixture result). Observe the write of `$54`
to `$2200` to distinguish completion from stale RAM. The programs then
stay in the `idle` loop with maskable interrupts disabled.

`make check` reads the result literals and entry metadata in the linked
images. Executing the guest programs and observing their RAM writes is a
separate emulator or hardware check. The HuCard layout uses the
[documented CPU reset mapping](https://magicengine.com/mkit/doc_hard_cpu.html).

## CD boot-sector skeleton

Sector 0 is zero-filled where a stock disc supplies its initial program
loader. Sector 1 has the authored information block. It selects one sector
starting at sector 2, to load at `$4000` and enter at `$4005`. The
assembler emits the short, NUL-terminated system identifier at sector 1
offset `$20` from the ASCII signature `PC Engine CD-ROM SYSTEM`. The
following vendor notice field is zero-filled. Sector 2 contains the
mailbox fixture, which a test harness can load into CD RAM bank `$80`
and enter with that bank mapped in MPR2.

This skeleton is suitable for sector and symbol tests and direct payload
execution. Booting through a stock System Card requires the initial
loader and its expected disc data. See the [IPL information block field
descriptions](https://www.pcengine-fx.com/forums/index.php?topic=18154.50)
and the [LLVM-MOS CD build notes](https://www.llvm-mos.org/wiki/PCE_target).
