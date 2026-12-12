/* SPDX-License-Identifier: MPL-2.0 */
SECTIONS {
  OVERLAY 0 : { .overlay { *(.overlay) } .cart { *(.cart) } }
  .writer 0xff1000 : { *(.writer) }
}
ASSERT(SIZEOF(.overlay) == 0x100, "vector overlay must cover one page")
