/* SPDX-License-Identifier: 0BSD */
#ifndef TOPSOUND_NGCD_H
#define TOPSOUND_NGCD_H

/* Player status bytes posted to the 68000 at $320000. */
#define TOPSOUND_NGCD_STOPPED 0
#define TOPSOUND_NGCD_READY 1
#define TOPSOUND_NGCD_PLAYING 2

/* Fixed jump-table offsets in loader.bin, from its linked base. */
#define TOPSOUND_NGCD_LOAD_PCM_OFFSET 0UL
#define TOPSOUND_NGCD_LOAD_Z80_OFFSET 4UL
#define TOPSOUND_NGCD_TICK_OFFSET 8UL
#define TOPSOUND_NGCD_STOP_OFFSET 12UL
#define TOPSOUND_NGCD_RESTART_OFFSET 16UL

/* Calling convention: standard m68k C stack ABI (src at 4(%sp), 32-bit
 * len at 8(%sp)). The upload routines preserve d2-d7 and a2-a6 and
 * clobber only d0, d1, a0 and a1; tick, stop and restart preserve all
 * data and address registers.
 *
 * Host watchdog: large uploads (up to 1 MiB for PCM RAM) exceed the
 * Neo Geo CD hardware watchdog timeout (~0.135 s), so the host must
 * disable the watchdog ($FF016F nonzero) or kick it from an interrupt
 * while uploads run. */

/* Upload the packed ADPCM-A image (0..0x100000 bytes) to PCM RAM.
 * A NULL pointer or zero length leaves PCM RAM untouched; lengths above
 * 0x100000 are clamped to 1 MiB. */
void topsound_ngcd_load_pcm(const unsigned char *src, unsigned long len);

/* Upload the Z80 player image (1..0x10000 bytes), release the sound
 * CPU and wait without timeout until it posts TOPSOUND_NGCD_READY.
 * A NULL pointer or zero length returns immediately without resetting
 * the sound CPU; lengths above 0x10000 are clamped to 64 KiB. */
void topsound_ngcd_load_z80(const unsigned char *src, unsigned long len);

/* Advance playback by one field. Call once per 68000 VBlank. */
void topsound_ngcd_tick(void);

/* Mute every voice and stop playback. */
void topsound_ngcd_stop(void);

/* Restart playback from the first field. */
void topsound_ngcd_restart(void);

#endif
