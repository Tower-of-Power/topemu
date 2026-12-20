<!-- SPDX-License-Identifier: MPL-2.0 -->
# TopEmu Game Boy Sound player

`player.asm` is the project-written RGBDS shell for running GBS v1 soundtracks
on TopEmu's Game Boy core. The core mounts a synthetic cartridge in memory.
Use `GbsFile::parse` to validate the input and read its metadata, then
`GbsPlayer::new` to start the default track. `step_frame` returns the signed
48 kHz stereo output from the normal board mixer. Selecting or restarting a
track starts the machine and sample grid at tick zero.

## Cartridge layout

| ROM offset | Contents |
| --- | --- |
| `$0000–$003F` | Eight RST vectors, patched to jump to `load_address + vector` when the target is present in the initial ROM window. Unused slots contain RET. |
| `$0040–$0060` | Interrupt vectors. The loader patches the selected vector to jump to the PLAY handler and leaves RETI at the others. |
| `$0100–$014F` | Cartridge entry and header. The logo field is all zero. The loader supplies the CGB flag, ROM and RAM geometry, and both checksums. |
| `$0150–$0152` | Zero-based track, TMA, and the GBS timer control byte, in that order. |
| `$0160–$01E5` | Startup, with the stack pointer operand at `$01CF` and the INIT operand at `$01D2`. |
| `$0200–$020B` | PLAY interrupt handler, with the PLAY operand at `$0205`. |
| `$0400` and up | The payload starts at its declared load address. Padding before it and after the last byte is zero-filled. |

The payload follows physical ROM offsets. For example, a payload loaded at
`$3FC0` starts with 64 bytes in bank 0, followed by bank 1 and then bank 2.
Cartridge sizes are powers of two, starting at two 16 KiB banks. Images with
up to 32 banks use MBC1 with 8 KiB of volatile cartridge RAM. Larger images
use MBC5 with the same RAM and support up to 256 banks. Bank 1 is active at
startup. Writes to `$2000–$2FFF` select the bank for either mapper. On larger
images, MBC5 retains its native semantics for bank 0 and `$3000–$3FFF`.

## Driver contract

- Deterministic handover starts the CPU at `$0100` on DMG-C or native CGB-E.
- Startup disables interrupts, enables cartridge RAM, and clears the mapped
  `$A000–$DFFF` RAM and HRAM. A power cycle clears the APU controls, and
  startup also initializes wave RAM and the APU length registers.
- Timer control bit 7 requests double speed via KEY1 and STOP on CGB-E.
  Startup initializes TMA and TIMA from the timer modulo byte and writes the
  low three control bits to TAC.
- INIT starts on the supplied stack with the zero-based track in A. The
  driver preserves changes INIT makes to timer registers, discards pending
  interrupts, then enables VBlank or timer interrupts according to control
  bit 2. Each interrupt calls PLAY with the current ROM bank mapping and
  preserves AF, BC, DE and HL around that call. INIT and PLAY return via RET.
- This shell supports the base GBS 1.02 format. The later bit-6 extension
  with rip-supplied interrupt handlers is outside its contract. The file's
  code runs with real cartridge and WRAM bank registers. The GBS
  specification directs rips to remove writes for switching RAM banks.

The layout and playback conventions come from Scott Worley's
[GBS File Specification 1.02](https://gist.github.com/jprjr/5432099c70792112e1a0a79cf2c84c54).
The assembly is original to TopEmu.

## Reproducible build

The script uses RGBDS 1.0.4 from `TOP_RGBDS/bin`, the project's default SDK
path, or `PATH`. The output is a 1 KiB driver template.

```bash
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
mkdir "$scratch/run1" "$scratch/run2"
for run in run1 run2; do
    TMPDIR="$scratch/$run" firmware/gb-gbs/build.sh "$scratch/$run/player.bin"
done
cmp "$scratch/run1/player.bin" "$scratch/run2/player.bin"
(cd "$scratch/run1" && sha256sum -c "$OLDPWD/firmware/gb-gbs/sha256")
```

The core embeds the sparse shell so playback can run independently of the
assembler. The integration test reconstructs the template, verifies the
SHA-256 manifest, and compares two fresh assemblies when RGBDS 1.0.4 is
available. When changing the assembly, update the embedded code and patch
offsets in `crates/top-core/src/gb/gbs.rs` and regenerate the manifest.
