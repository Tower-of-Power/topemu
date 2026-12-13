/* SPDX-License-Identifier: 0BSD */
#ifndef TOPSOUND_H
#define TOPSOUND_H

#define TOPSOUND_SONG_ADDRESS 0x7FF0UL
#define TOPSOUND_EMPTY 0
#define TOPSOUND_READY 1
#define TOPSOUND_PLAYING 2

void topsound_init(void);
long topsound_load_song(const void *song);
long topsound_play(void);
void topsound_stop(void);
long topsound_status(void);

#endif
