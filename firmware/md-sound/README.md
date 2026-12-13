# TopSound VBlank feasibility cart

The embedded sources and generated stream are original 0BSD material.
Include [LICENSE](LICENSE) when packaging them. The assembler wrapper and
the host measurement test are MPL-2.0.

## Reproduce

From the repository root, with Python 3 and GNU coreutils, use a build
directory outside the checkout.

```sh
tools/build-x32-binutils.sh --z80
export CARGO_TARGET_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/m14-2-target"
export TOP_MD_SOUND_BUILD="$CARGO_TARGET_DIR/sound"
firmware/md-sound/build.sh "$TOP_MD_SOUND_BUILD"
RUST_MIN_STACK=67108864 cargo test -p top-core --features md-bench --test md_sound -- --ignored --nocapture
```

The optional SDK target shares the existing Binutils 2.44 prefix
(`TOP_X32_SDK`). The test can also consume that directory of prebuilt carts
without a Z80 toolchain. Both paths check [sha256](sha256). For intentional
fixture changes, inspect the rebuilt images after the digest failure, then
regenerate the manifest with
`(cd "$TOP_MD_SOUND_BUILD" && LC_ALL=C sha256sum *.bin) > firmware/md-sound/sha256`
in a clean output directory. Never commit the images.

## Stream and markers

[cart.s](cart.s) starts [player.s](player.s) in local RAM. The first
IM 1 write to Z80 RAM $1FF0 marks song time zero. Every subsequent
write there starts another half-open tick. The value is immaterial.
$1FF1 marks completion, eight T before EI and HALT have both retired.
[fixtures.py](fixtures.py) supplies four records and a zero count to stop
on the fifth marker. The loader selects the player variant at assembly time.

Each record begins with a little-endian 16-bit slot count. Plain slots
contain a tag and payload. DAC slots prefix those with one unsigned PCM
byte, even in a bank-change slot. The DAC player selects $2A before the
first marker and restores that selection after every FM pair. DAC enable
is a scheduled $2B write. Zero slots terminates either stream.

| Tag | Payload | Operation |
|---|---|---|
| 0, 2 | register, data | YM part I or II |
| 4 | byte | PSG |
| 5 | next bank | DAC only. Read the bank byte at $FFFF, shift A15–A22 then a zero A23, resume at $8000 |
| 6 | none | Plain idle slot, or DAC sample without a companion write |

The canonical plain empty tick is `01 00 06`. It waits for the next
VBlank with no chip strobes. Ordinary records start at ROM $8000. The crossing fixture starts at
$FEFF, so its header, 63 four-byte slots and three-byte switch slot fill
the rest of bank 1 exactly. The next sample is at ROM $10000. Plain lists
must stay within a bank. This is a feasibility format for trusted streams.
The [measured schedule](../../docs/specs/music/topsound-driver.md) defines
the supported envelope.

## Trace output

The suffix `-0` means an idle 68k and `-1` runs the VBlank load.
The test prints one line per tick. Time values are in MCLK. Spacing lists
address to data, data to next address and consecutive data minima.
`host` gives the DMA command, final source read, BUSREQ assertion and
release relative to INT, or zeros when idle. `stall` is the elapsed excess
over the nominal Z80 path. `jitter` is the largest absolute write error
relative to the schedule anchored at the first marker. Set
`TOP_MD_SOUND_TRACE=1` and add `--test-threads=1` after the Cargo separator
to print every observed and scheduled edge in fixture order.
