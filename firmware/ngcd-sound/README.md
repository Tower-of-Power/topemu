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

There is no separate environment variable for a prebuilt Neo Geo CD
runtime: `crates/top-music/build.rs` reads `ngcd-player.bin` and
`ngcd-loader.bin` from `TOP_MD_SOUND_RUNTIME` and verifies them against
[runtime.sha256](runtime.sha256). See the
[Mega Drive runtime README](../md-sound/README.md) for the full list of
files expected in that directory.

## Host integration contract

Link or copy `loader.bin` into 68000 memory and call its jump-table
entries using the standard m68k C stack ABI (`src` at `4(%sp)` and
32-bit `len` at `8(%sp)`, matching `topsound_ngcd.h`; routines preserve
`d2-d7`/`a2-a6` and clobber only `d0`/`d1`/`a0`/`a1`, while `tick`,
`stop` and `restart` clobber no data or address registers). Note:
repository-relative paths below refer to the TopEmu source tree.

1. Disable the Neo Geo CD watchdog (`$FF016F` nonzero) or kick it from
   an interrupt while uploads run: a full 1 MiB PCM upload exceeds the
   ~0.135 s hardware watchdog timeout.
2. Call `topsound_ngcd_load_pcm(pcm, pcm_len)` with the `pcm.bin`
   bytes. Lengths above 512 KiB continue into PCM bank 1; NULL or zero
   leaves PCM RAM untouched, and lengths above `0x100000` are clamped to
   1 MiB.
3. Call `topsound_ngcd_load_z80(z80, z80_len)` with the `z80.bin`
   bytes. NULL or zero returns without resetting the Z80 and lengths
   above `0x10000` are clamped to 64 KiB; otherwise the routine holds the
   sound CPU in reset during the copy, releases it, and polls the sound
   mailbox at `$320000` without timeout until the player posts READY (1).
4. Enable the LSPC VBlank interrupt (level 1, mask `$FF0004` =
   `$0030`, acknowledge by writing bit 2 to `$3C000C`) and call
   `topsound_ngcd_tick()` from the VBlank handler once per field.
   The other mailbox bytes read at `$320000` are READY (1),
   PLAYING (2) after each dispatched field and STOPPED (0) after
   the mute sequence.
5. `topsound_ngcd_stop()` mutes all FM, SSG and ADPCM-A voices;
   `topsound_ngcd_restart()` returns the stream to its first field
   (posting READY (1) until the next tick).

The player runs from Z80 RAM at `$0000` with its stack at `$FFF0`.
It writes a field marker to `$FE00` (an incrementing counter) at
each dispatch, so a host debugger or test observer can time fields
without touching the mailbox. The first YM2610 strobe of a field
lands 159 Z80 T-states after the marker and strobes are 76 T-states
apart, which exceeds the YM2610 register busy wait, for at most 879
strobes per field (reserving 640 T-states per field for NMI entry,
wait checks and footer dispatch); the timing constants live in
`crates/top-music/src/compiler/ngcd.rs`. A field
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
