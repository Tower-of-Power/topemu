# SPDX-License-Identifier: MPL-2.0
# Result mailbox of the synthetic Neo Geo cartridge. All fields are big-endian
# words or longwords in user work RAM, so a test reads them with ordinary 68000
# bus reads. See README.md for the stage and status codes.
        .equ MAILBOX,       0x100000
        .equ MB_MAGIC,      0x00    | long: 'TNGC' once the program has started
        .equ MB_VERSION,    0x04    | word: mailbox layout version, 1
        .equ MB_STAGE,      0x06    | word: last stage entered, 0 before stage 1
        .equ MB_STATUS,     0x08    | word: 0 running, 1 pass, 0x8000|stage fail
        .equ MB_DETAIL,     0x0a    | word: stage-specific detail on failure
        .equ MB_PSUM,       0x0c    | long: sum of the first 64 KiB of P as words
        .equ MB_REPLY,      0x10    | word: Z80 reply to the reset-handshake command
        .equ MB_REPLY2,     0x12    | word: Z80 reply to the second command
        .equ MB_SCRATCH,    0x20    | 32 bytes: RAM readback area

        .equ MAGIC,         0x544e4743
        .equ CMD_PING,      0x01
        .equ CMD_PLAY,      0x02
        .equ REPLY_XOR,     0x5a
