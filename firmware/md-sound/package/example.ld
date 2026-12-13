/* SPDX-License-Identifier: 0BSD */
ENTRY(boot)
SECTIONS {
  .text 0 : { *(.text) }
  .song 0x7ff0 : { *(.song) }
}
ASSERT(SIZEOF(.text) <= 0x7ff0, "host code overlaps the TopSound blob")
