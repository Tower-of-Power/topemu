| SPDX-License-Identifier: MPL-2.0
| Authored vector ROM double. The fixture masks interrupts across ADEN.
.include "layout.inc"
    .long MAIN_STACK,IP_RAM
    .rept 62
    .long IP_RAM
    .endr
