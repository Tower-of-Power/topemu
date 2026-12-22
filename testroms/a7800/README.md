# Atari 7800 test cartridges

Project-authored cartridges that can pass the NTSC BIOS signature check.
They build with `ca65` and `ld65` from
[cc65](../README.md#nes-ca65) and never enter git.

```sh
make -C testroms/a7800 OUT="$HOME/.cache/topemu-scratch/a7800"
```

| File | Contents | Needs |
|---|---|---|
| `mailbox-unsigned.bin` | the linked 16 KiB image, signature field zero | nothing |
| `mailbox-invalid.bin` | valid footer, bad signature: the NTSC BIOS locks 2600 mode | nothing |
| `mailbox-valid.bin` | signed with the user's key | BIOS and key |

The PAL BIOS does not check signatures. Real-BIOS behaviour is confirmed by
I-A78-BOOT, not by this build.

## Signing

[`tools/a7800_sign.py`](../../tools/a7800_sign.py) implements the signature
section of the [board spec](../../crates/top-core/src/a7800/board.rs). The
repository holds no vendor value. Supply both files yourself:

- `TOP_A7800_BIOS`: the NTSC BIOS, SHA-1
  `d9d134bb6b36907c615a594cc7688f7bfcef5b43`. The modulus and the
  substitution table are read from it.
- `TOP_A7800_SIGNING_KEY`: a text file with the two factors of the modulus,
  one `p=<hex>` line and one `q=<hex>` line. Keep it outside the repository.

```sh
python3 tools/a7800_sign.py sign in.bin out.bin
python3 tools/a7800_sign.py verify out.bin
python3 tools/a7800_sign.py invalidate in.bin bad.bin
```

`sign` and `verify` accept raw images and images with a 128-byte `.a78`
header. Of an image over 48 KiB only the last 16 KiB is signed. The exit code
is 0 on success, 1 when `verify` finds a bad signature and 2 on an error.

## Tests

```sh
python3 -m unittest tools.tests.test_a7800_sign
```

Throwaway keys and tables cover the round trip. Two more tests run when the
variables above are set; `TOP_A7800_RETAIL_ROM` names a retail NTSC
cartridge to verify against the BIOS.

## Mailbox

The cartridge writes `TOPS` at `$1800` (the `T` last) and schema version 1 at
`$1804`, then holds a solid green screen.

## MARIA timing

`make -C testroms/a7800 maria-timing OUT=<scratch-dir>` links the unsigned
`maria-timing.bin` fixture. It counts incoming-zone DLIs at `$0040`, uses
WSYNC before a live background/palette/CTRL change, and exercises both
kinds of H16 holes and display-list cutoff. The ignored
`maria_timing_oracle_golden` test consumes the raw output through the
synthetic locked-board fixture, via `TOP_A7800_MARIA_TIMING_ROM`. Oracle
capture settings and the distinction between raster and bus witnesses
are in [A7800-ORACLE.md](../../docs/tools/A7800-ORACLE.md).
