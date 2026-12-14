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

/* Upload the packed ADPCM-A image (0..0x100000 bytes) to PCM RAM.
 * A NULL or zero-length upload leaves PCM RAM untouched. */
void topsound_ngcd_load_pcm(const unsigned char *src, unsigned int len);

/* Upload the Z80 player image (1..0x10000 bytes), release the sound
 * CPU and wait until it posts TOPSOUND_NGCD_READY. */
void topsound_ngcd_load_z80(const unsigned char *src, unsigned int len);

/* Advance playback by one field. Call once per 68000 VBlank. */
void topsound_ngcd_tick(void);

/* Mute every voice and stop playback. */
void topsound_ngcd_stop(void);

/* Restart playback from the first field. */
void topsound_ngcd_restart(void);

#endif
