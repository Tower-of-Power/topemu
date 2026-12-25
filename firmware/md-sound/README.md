# TopSound Mega Drive runtime

The [shell](shell.s), [Z80 player](player.s) and feasibility stream are original
0BSD material. The assembler wrappers and host tests are MPL-2.0.

## Standalone cartridge

`top-music export song.topsong --rom out.bin [--subsong N] [--region ntsc|pal]`
plays the selected subsong and repeats its compiled loop when present.
The export defaults to the song's render profile. The cartridge displays `[ext.metadata].title` in its built-in
font, or `TOPSOUND` if there is no title. Music and samples retain their
owners' rights. The exported cartridge includes the [0BSD notice](LICENSE)
at ROM offset `$4000`.

Cargo builds and embeds three fragments, `shell.bin`, `player-plain.bin`
and `player-dac.bin`. It assembles them using Binutils 2.44 by default.
On hosts without the cross-assemblers, assemble the fragments on another
host and set `TOP_MD_SOUND_RUNTIME` to the directory containing them.
The runtime build also emits `sms-player.bin` for the
[8-bit TopSound player](../sms-sound/README.md).
Both paths verify [runtime.sha256](runtime.sha256). The built CLI can
export with no assembler, firmware files or network access.

A macOS source build works the same way: run the first command below once,
then `cargo build --locked --release -p top-app`. To build without the
cross-assemblers, set `TOP_MD_SOUND_RUNTIME` to a directory containing all
prebuilt fragments verified by `crates/top-music/build.rs` (there is no
separate variable for SMS or Neo Geo CD): the Mega Drive files from
[runtime.sha256](runtime.sha256) (`player-dac.bin`, `player-plain.bin`,
`shell.bin`, `mode1-shell.bin`, `mode1-sub.bin`, `pwm-host.bin`,
`pwm-player.bin`), `sms-player.bin` from
[sms-sound/runtime.sha256](../sms-sound/runtime.sha256), and
`ngcd-player.bin` and `ngcd-loader.bin` from
[ngcd-sound/runtime.sha256](../ngcd-sound/runtime.sha256). Also set
`TOP_OPEN_TMSS_BUILD` to the open TMSS image described in
[its README](../md-tmss/README.md).

```sh
tools/build-x32-binutils.sh --z80
firmware/md-sound/build-runtime.sh /path/outside/checkout/md-sound
export TOP_MD_SOUND_RUNTIME=/path/outside/checkout/md-sound
RUST_MIN_STACK=67108864 cargo test -p top-core --test md_music_l2 -- --nocapture
```

For intentional runtime changes, inspect the rebuilt fragments after
the digest failure and regenerate `runtime.sha256` with
`LC_ALL=C sha256sum player-dac.bin player-plain.bin shell.bin` from the
fragment directory. Commit the sources and digests only.

## Homebrew package

`top-music export song.topsong --package DIR [--host-reserve N]` writes
the Z80 binary, banked song, 68000 API, declarations and example host. See
the [package README](package/package.md) for the ABI, cart placement and
host timing. The example runs headlessly in the L2 test:

```sh
RUST_MIN_STACK=67108864 cargo test -p top-core --test md_music_l2 -- --ignored --nocapture
```

## Reproduce the M14-2 feasibility measurements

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
$1FF1 marks completion. The feasibility player takes eight more T to
retire EI and HALT. The export player also pads to a stable interrupt phase.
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
| 5 | next bank | Read the bank byte from the current window, shift A15–A22 then a zero A23, continue at $8000 |
| 7 | bank, address low, address high | Read the loop target in the current window, switch banks and continue at that address next field |
| 6 | none | Plain idle slot, or DAC sample without a companion write |

The canonical plain empty tick is `01 00 06`. It waits for the next
VBlank with no chip strobes. Ordinary records start at ROM $8000. The
crossing fixture starts at $FEFF, so its header, 63 four-byte slots and
three-byte switch slot fill
the rest of bank 1 exactly. The plain crossing fixture uses 82 FM slots
and a switch starting from $FF06. Both continue at ROM $10000. Exported
records can switch before hitting the window edge. A looping export uses
tag 7 at the end of the last tick and keeps the existing chip state.
This format assumes trusted streams.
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


The runtime build also assembles the Mode 1 cartridge shell, its
[Sub CPU program](mode1-sub.s), and the [32X host and master players](32x/host.md).
The 32X player requires the SH-2 target of GNU Binutils 2.44. The two
expansion outputs use the same 0BSD notice as the MD player.
