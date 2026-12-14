<!-- SPDX-License-Identifier: 0BSD -->
# TopSound for Neo Geo CD

The 0BSD package plays a compiled subsong on the Neo Geo CD YM2610
(OPNB). `z80.bin` pairs the Z80 player with the field stream,
`pcm.bin` holds the packed ADPCM-A samples for PCM RAM, and
`loader.bin` holds the position-independent 68000 routines that
upload both images and clock the player once per VBlank. Assembly
sources and a C header ship alongside the binaries.

Build the runtimes with GNU Binutils 2.44 for `z80-elf` and
`m68k-elf`:

```sh
bash firmware/ngcd-sound/build-runtime.sh /path/to/firmware-output
```

## Host integration contract

Link or copy `loader.bin` into 68000 memory and call its jump-table
entries (`topsound_ngcd.h` lists the fixed offsets, and the same
symbols assemble from `loader.s`):

1. Call `topsound_ngcd_load_pcm(pcm, pcm_len)` with the `pcm.bin`
   bytes. Lengths above 512 KiB continue into PCM bank 1; the
   maximum upload is 1 MiB.
2. Call `topsound_ngcd_load_z80(z80, z80_len)` with the `z80.bin`
   bytes. The routine holds the sound CPU in reset during the copy,
   releases it, and returns once the player posts READY (1) to the
   sound mailbox at `$320000`.
3. Enable the LSPC VBlank interrupt (level 1, mask `$FF0004` =
   `$0030`, acknowledge by writing bit 2 to `$3C000C`) and call
   `topsound_ngcd_tick()` from the VBlank handler once per field.
   The other mailbox bytes read at `$320000` are READY (1),
   PLAYING (2) after each dispatched field and STOPPED (0) after
   the mute sequence.
4. `topsound_ngcd_stop()` mutes all FM, SSG and ADPCM-A voices;
   `topsound_ngcd_restart()` returns the stream to its first field.

The player runs from Z80 RAM at `$0000` with its stack at `$FFF0`.
It writes a field marker to `$FE00` (an incrementing counter) at
each dispatch, so a host debugger or test observer can time fields
without touching the mailbox. The first YM2610 strobe of a field
lands 159 Z80 T-states after the marker and strobes are 76 T-states
apart, which exceeds the YM2610 register busy wait; the timing
constants live in `crates/top-music/src/compiler/ngcd.rs`. A field
record is a little-endian strobe count followed by that many
`(port, value)` pairs for ports `$04`–`$07` and a little-endian
next-record address; count `$FFFF` is the stop record that keys
off every voice.

The headless L2 harness in
`crates/top-core/tests/ngcd_music_l2.rs` boots a synthetic system
ROM (no stock firmware), uploads this package through the loader,
and checks the strobe sequence, PCM RAM contents and rendered
audio against the compiler schedule with zero timing jitter.

Standalone Neo Geo CD disc export is **not** part of this package:
the minimum bootable disc layout remains open in
[U-0922](../../docs/unknowns/U-0922-ngcd-music-disc-boot.md).
