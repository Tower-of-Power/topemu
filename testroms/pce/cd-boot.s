; SPDX-License-Identifier: MPL-2.0

.include "mailbox.inc"
.export boot_record, boot_entry, mailbox_result, idle

.segment "BOOT_RECORD"
boot_record:
    .byte $00, $00, $02, $01       ; Read one sector starting at sector 2
    .word mailbox_result           ; Load address
    .word boot_entry               ; Execution address
    .res 5, $00                    ; MPR2–MPR6 bank offsets from $80
    .byte $60                      ; No opening display or sound
    .res $20 - (* - boot_record), $00
    .asciiz "PC Engine CD-ROM SYSTEM"
    .res $6A - (* - boot_record), $00
    .byte "TOP Emu Boot    ", "TOP000"

.segment "CODE"
mailbox_result:
    mailbox_payload $43

boot_entry:
    publish_mailbox mailbox_result
idle:
    bra idle
