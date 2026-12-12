/* SPDX-License-Identifier: MPL-2.0 */
.equ IP_RAM,        0xff2000
.equ MAIN_STACK,    0xfffffc
.equ MAILBOX,       0xff0000
.equ SP_RAM,        0x6000
.equ SUB_STACK,     0x7fff0
.equ STREAM_WORDS,  32
.equ STREAM_SUM,    0x13e7a550
.equ STREAM_OFFSET, 0x100
.equ SUB_BOOTED,    0x424f
.equ STREAM_CMD,    0x1234

.equ MARS_ID,       0xa130ec
.equ ADAPTER,       0xa15100
.equ DREQ,          0xa15106
.equ FIFO_COUNT,    0xa15110
.equ FIFO,          0xa15112
.equ COMM,          0xa15120
.equ M_OK,          0x4d5f4f4b
.equ S_OK,          0x535f4f4b
.equ CD_TOKEN,      0x5f43445f
.equ DMA_ARMED,     0x4152
.equ DMA_DONE,      0x444d
.equ SLAVE_SEEN,    0x5343
.equ SLAVE_ENTERED, 0x5348

.equ CD_BIOS_TAG,   0x43443258
.equ CD_BIOS_PROBE, 0x200
.equ CD_BACKUP,     0x300
.equ CD_PANEL,      0x320
.equ GATE,          0xa12000
.equ DRAW,          0x840000
.equ SUB_WORD,      0x080000

.equ SH_VECTORS_M,  0x06000000
.equ SH_VECTORS_S,  0x06000400
.equ SH_ENTRY_M,    0x06000800
.equ SH_ENTRY_S,    0x06000a00
.equ SH_LENGTH,     0x1000
.equ SH_RESULTS,    0x26002000
.equ SH_DMA_BUFFER, 0x26002100
.equ CART_PAYLOAD,  0x2000
