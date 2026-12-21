/* SPDX-License-Identifier: MPL-2.0 */

OUTPUT_FORMAT("elf32-v810")
OUTPUT_ARCH(v810)
ENTRY(_reset)

mailbox = 0x00001000;

SECTIONS
{
    .text 0xfff00000 : { *(.text.boot) }
    .reset 0xfffffff0 : { KEEP(*(.reset)) }
    .rom_end 0xfffffffa : { BYTE(0); . += 5; }

    .debug_info   0 : { *(.debug_info) }
    .debug_abbrev 0 : { *(.debug_abbrev) }
    .debug_line   0 : { *(.debug_line) }
    .debug_aranges 0 : { *(.debug_aranges) }
    .debug_ranges 0 : { *(.debug_ranges) }
    .debug_str    0 : { *(.debug_str) }
}

ASSERT(ADDR(.text) + SIZEOF(.text) <= ADDR(.reset), "boot program overlaps reset")
ASSERT(SIZEOF(.reset) == 10, "reset trampoline size changed")
