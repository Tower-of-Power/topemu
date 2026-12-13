# Mega EverDrive PRO 32X fixture

This authored 68000 cartridge switches SSF window 1 to bank 8, checks the
mapped word, and probes the MD+ interface before and after the key write.
It submits play, stop, and a third command to the two-entry queue, waits
for the queue to drain, and writes `PASS` at `$FF0100`.

Build with GNU Binutils 2.44 and the same m68k prefix as the 32X fixtures.

```sh
out=$(mktemp -d)
CROSS="$HOME/.local/opt/top-x32-binutils-2.44/bin/m68k-elf-" testroms/32x-pro/build.sh "$out"
TOP_PRO_FIXTURE="$out/pro.32x" cargo test -p top-core --lib pro_authored -- --ignored
rm -r "$out"
```

The test mounts synthetic numbered PCM tracks and uses the emulator-only
contract in [RAM carts §§4–5](../../crates/top-core/src/x32/pro.rs and ../../crates/top-core/src/x32/pro/music.rs).
Confidence is single-source for that model. The cartridge has no hardware
run or commercial game data.
