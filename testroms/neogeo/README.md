# Neo Geo cartridge fixtures

A synthetic cartridge authored for TopEmu, so later Neo Geo cuts can build
test cartridges without commercial media. It contains no ROM, BIOS or
extracted data. All bytes come from the sources in this directory.

```sh
make -C testroms/neogeo          # toolchain, cartridge and packed image
make -C testroms/neogeo check    # also diff against expected.manifest
```

Output goes to `~/.cache/topemu/neogeo/fixtures` (override with `OUT=`).
Nothing generated is committed. The build needs GNU Make 4.3 or newer, Python 3, curl,
GCC, G++, GNU tar and bzip2 for the toolchain, and Rust for the packer. SDCC's
configure also needs the Boost Graph headers. The toolchain script downloads a
pinned copy when the system has none.

## Toolchain pin

[ngdevkit-toolchain][1] is the collection of open-source projects behind the
ngdevkit SDK. [`tools/build-ngdevkit-toolchain.sh`](../../tools/build-ngdevkit-toolchain.sh)
builds it from the exact upstream commit and the exact source archives
below. It checks every SHA-256 and builds nothing from a mismatching archive.
The install goes to `~/.cache/topemu/ngdevkit/ngdevkit-toolchain-5479fbf10bfb`.

| Component | Version | SHA-256 of the source archive | Used for |
| --- | --- | --- | --- |
| ngdevkit-toolchain | commit `5479fbf10bfb214e1476412c62013244447a9f18` (2026-11-22) | `918a80c357c109965f805dc427e64c3696b078614474631b4a12796a801f20ec` | build recipes and patches |
| GNU Binutils, target `m68k-neogeo-elf` | 2.44 | `f66390a661faa117d00fab2e79cf2dc9d097b42cc296bf3f8677d1e7b452dc3a` | 68000 assembler, linker, objcopy |
| SDCC, Z80 port only, prefix `z80-neogeo-ihx-` | 4.4.0 | `ae8c12165eb17680dff44b328d8879996306b7241efa3a83b2e3b2d2f7906a75` | Z80 assembler and linker |
| GCC, target `m68k-neogeo-elf` (`--with-gcc`) | 15.3.0 | `fa59c1beef8995f27c4d71c1df227587189315d3e6faff1bb4306e61b0c530eb` | C for later carts; not built by default |
| newlib (`--with-gcc`) | 4.0.0 | `71ffb00979ce978216debb2b037dc8b1b3d780ebc2e0fa0e2757188704291052` | C library for later carts |
| Boost headers (fallback) | 1.86.0 | `1bed88e40401b2cb7a1f76d4bab499e352fa4d0c5f31c0dbae64e24d34d7513b` | SDCC configure, only when absent |

Install with `tools/build-ngdevkit-toolchain.sh` (assembler, linker and Z80
tools, enough for this cartridge) or `tools/build-ngdevkit-toolchain.sh
--with-gcc` (adds the C compiler for later carts; pinned here but not built or
qualified in this cut). Set `NGDEVKIT_JOBS` to change
the default of four build jobs. Set `TOPEMU_NGDEVKIT_CACHE` to move the install.

ngdevkit itself publishes only nightly tags and no release assets, so the pin
is a commit of its toolchain repository. This cartridge is assembly only and
uses nothing from the ngdevkit libraries. Later C carts that want them pin
the `ngdevkit` repository the same way in their own cut.

## The cartridge

| Region | Size | Content |
| --- | --- | --- |
| P | 128 KiB | 68000 self-test, vector table, header, entry jumps, settings block and a zero-filled 122-byte hole for the BIOS-supplied block (below); padded with `$FF` |
| S | 32 KiB | tile 0 blank, tile 1 solid colour 1, the rest a fixed pattern |
| M1 | 64 KiB | Z80 program: NMI command handler, reply, ADPCM-A key-on; padded with `$FF` |
| V-A | 64 KiB | layout-agnostic test pattern |
| V-B | 64 KiB | layout-agnostic test pattern |
| C | 128 KiB | layout-agnostic test pattern |

Cartridge RAM size is 0 and the recipe id is `synthetic-oracle1-v1`. The
regions are the bytes as stored; the byte order, plane interleave and padding
rules of normalized regions belong to S-NG-CART and I-NG-PREP1, which may
regenerate the C and V patterns. The P and M1 programs and the S tiles are
final for this cut.

The P program keeps every interrupt masked. Unexpected exceptions land in
`fault`, which sets status `$80FF`. It reports through a mailbox in user work
RAM at `$100000`:

| Offset | Size | Field |
| --- | --- | --- |
| `$00` | long | magic `$544E4743` (`TNGC`) once the program starts |
| `$04` | word | mailbox version, 1 |
| `$06` | word | last stage entered; 0 before stage 1 |
| `$08` | word | status: 0 running, 1 pass, `$8000` + stage on failure, `$80FF` on an exception |
| `$0A` | word | failure detail: stage 1 pattern index; stage 4 command (1 or 2) |
| `$0C` | long | sum of the first 64 KiB of P as big-endian words |
| `$10` | word | Z80 reply to command 1, expected `$5B` (`$01` xor `$5A`) |
| `$12` | word | Z80 reply to command 2, expected `$58` (`$02` xor `$5A`) |
| `$20` | 32 bytes | scratch for the stage 1 readback |

Stages: 1 work RAM readback with three patterns; 2 P ROM word sum; 3 palette
and fix-layer writes (no readback, visible in a frame); 4 two Z80 commands,
each polled for its reply. A pass ends at stage 4 with status 1, then the
program kicks the watchdog forever. The C and V regions are data only in this
cut; later cuts exercise them through video and ADPCM-A.

The register addresses, Z80 ports and header layout come from community
documentation. The oracle qualified the work RAM, P read, watchdog, sound
command and reply, Z80 handshake and entry paths on MAME 0.289; the palette,
LSPC and ADPCM-A writes are not read back
([U-2415](../../docs/unknowns/U-2415-neogeo-fixture-register-assumptions.md)).
Neither the build nor the packing format depends on the answer.

## Booting it on a real BIOS: the block stays BIOS-supplied

Both BIOS images compare 122 bytes at the address stored at `$182` with a block
held in their own ROM
([U-2449](../../docs/unknowns/U-2449-neogeo-bios-cartridge-acceptance.md)). That
block is vendor material and is not in this repository. The fixture reserves
a zero-filled hole of that size at P `$10000` and points `$182` at it. Its other
BIOS-facing parts are our own: vector 25 is the BIOS vertical-blank entry
`$C00438`, and the region table at `$116` points at a 64-byte settings block at
`$140`.

**Any harness that boots this cartridge on a real BIOS copy must write the
block from the user's BIOS image into the hole at run time**, in a private copy
of the P image, and never commit or print it.
[`tools/neogeo_oracle.py`](../../tools/neogeo_oracle.py) shows how: a probe run
with the hole empty finds the block on the BIOS bus from the compare, and a
second run boots the filled copy. The fixture hash and `expected.manifest` are
those of the empty hole, so they do not depend on a BIOS revision.

## Prepared-image packing format

[`top-content::neogeo::prepared`](../../crates/top-content/src/neogeo/prepared.rs)
documents the container in its module header: versioned header, recipe id,
cartridge RAM size, per-region SHA-256 and a manifest digest. The build packs
the six regions into `synthetic.tpi` and writes `synthetic.manifest`. The
committed [`expected.manifest`](expected.manifest) is that manifest: it pins the
SHA-256 of every region and the manifest digest, which is the compatibility
identity of the fixture. `make check` rebuilds and diffs it.
Pack other region files with `cargo run -p top-content --example neogeo_pack`.

## Oracle run

[`oracle.manifest`](oracle.manifest) records what MAME (the pinned oracle) saw
when it loaded this cartridge: region hashes, lengths and byte order, a 20,000
instruction 68000 trace and a 5,000 instruction Z80 trace by hash, and whether
the BIOS starts the cartridge. The dumps and traces are private and stay in the
maintainer's corpus. The qualification note, the pinned build and the limits are
the header of
[`crates/top-content/tests/neogeo_oracle.rs`](../../crates/top-content/tests/neogeo_oracle.rs).
The procedure is `tools/neogeo_oracle.py`. Result in short: the regions match,
the traces repeat, and with the BIOS block filled in at run time both the MVS
and the AES BIOS start the program, which reaches the mailbox with status 1 at
stage 4. The first 20,000 instructions of the cartridge's own code are pinned
by hash (`cart-trace` lines).

## The ADPCM-B variant (`synthetic-adpcmb-v1`)

I-NG-OPNB2 (#879) needs an ADPCM-B tone. The base cartridge above is unchanged
(recipe `synthetic-oracle1-v1`, `expected.manifest`, `oracle.manifest`). A
second image shares its P, S, V-A and C and differs in two regions:

- M1 is `sound.s` assembled with `ADPCM_B` defined (`sound_b.s`). Command 2
  programs ADPCM-B in the manual's order (one block at V-B 0, Delta-N `$2000`,
  level `$FF`, left and right, start) instead of ADPCM-A. Without `ADPCM_B` the
  base M1 bytes are exactly what they were.
- V-B starts with a 256-byte tone: a triangle wave of 32 nibbles a period and
  amplitude 8,000, encoded by `mkregions.py --adpcm-b` with an integer-only
  ADPCM-B encoder. The rest of V-B is the old pattern.

`make -C testroms/neogeo check` builds both and diffs `expected.manifest` and
[`expected-adpcmb.manifest`](expected-adpcmb.manifest). The identity pins are the
two manifests, `crates/top-content/tests/neogeo_oracle.rs` (reads both, and
`oracle-adpcm-b.manifest`) and `crates/top-opnb/src/adpcm_b_tests.rs`
(`TONE`). No other test pins a region hash.

[`oracle-adpcm-b.manifest`](oracle-adpcm-b.manifest) records the MAME 0.289 run:

```sh
SDL_VIDEODRIVER=dummy SDL_AUDIODRIVER=dummy \
  python3 tools/neogeo_oracle.py --adpcm-b --regions <regions-b dir> \
  --bios-dir <dir with neogeo.zip> --work <fresh dir> --private <dir> \
  --manifest oracle-adpcm-b.manifest
```

It boots the MVS board with the run-time BIOS block fill, records MAME's output
with `-wavwrite` and compares it with `tools/neogeo_adpcm_b.py`, an independent
model of the OPNB section 8.3. Result: correlation 0.999999 over the burst, gain
0.9798 (MAME's 0.98), channels equal, two runs identical. After the sample ends
MAME holds its last level where the contract returns to zero (U-2472). Only
the manifest is committed. The AES board was not run: its BIOS set was not on
the machine.

## The link-window variant (`synthetic-link1-v1`)

I-NG-LINK1 (#1063) adds `cart_link.s`, an authored 68000 self-test whose header
carries NGH `0x0006` (`LinkProfile::Linkable`) and polls `$200000`/`$200001`
plus plain banked P at `$200002`, writing the observed bytes to `MB_SCRATCH`
(`$100020..$100029`) and verifying the no-partner stub (`single-source (FBNeo)`,
U-2428). Build with `make -C testroms/neogeo link`. It stays outside `make check`
with no committed `expected-link.manifest` until the M-NG cleanup pass assembles
and pins it.

## References

1. [ngdevkit-toolchain][1], Damien Ciabrini, LGPL-3.0-or-later. Consulted for
   the component list, versions and build recipe only.
2. Neo Geo Development Wiki, public memory-map, LSPC, system-register and
   Z80-port pages, for the register assumptions in U-2415. No emulator or
   vendor source was consulted. Confidence: community documentation.

[1]: https://github.com/dciabrin/ngdevkit-toolchain
