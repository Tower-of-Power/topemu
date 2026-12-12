/* SPDX-License-Identifier: MPL-2.0 */
SECTIONS {
  .boot 0 : { *(.boot) }
  .vectors vector_base_address : { *(.vectors) }
  .payload payload_address : { *(.payload) }
}
