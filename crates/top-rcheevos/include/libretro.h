/* SPDX-License-Identifier: MPL-2.0
 *
 * Minimal clean-room libretro memory-map definitions for compiling vendored
 * rcheevos `src/rc_libretro.c` without pulling in an external libretro header.
 * Field order, types and constants match the published libretro API (with
 * `retro_memory_descriptor`, `retro_memory_map`, `RETRO_MEMORY_SAVE_RAM`, and
 * `RETRO_MEMORY_SYSTEM_RAM` also declared in `crates/top-libretro-abi/src/lib.rs`).
 */
#ifndef TOP_RCHEEVOS_LIBRETRO_SHIM_H
#define TOP_RCHEEVOS_LIBRETRO_SHIM_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define RETRO_MEMORY_SAVE_RAM 0
#define RETRO_MEMORY_SYSTEM_RAM 2
#define RETRO_MEMORY_VIDEO_RAM 3

struct retro_memory_descriptor {
  uint64_t flags;
  void *ptr;
  size_t offset;
  size_t start;
  size_t select;
  size_t disconnect;
  size_t len;
  const char *addrspace;
};

struct retro_memory_map {
  const struct retro_memory_descriptor *descriptors;
  unsigned num_descriptors;
};

#ifdef __cplusplus
}
#endif

#endif /* TOP_RCHEEVOS_LIBRETRO_SHIM_H */
