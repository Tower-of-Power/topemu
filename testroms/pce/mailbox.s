; SPDX-License-Identifier: MPL-2.0

.include "mailbox.inc"
.export reset, mailbox_result, idle

.segment "CODE"
mailbox_result:
    mailbox_payload $42

reset:
    publish_mailbox mailbox_result
idle:
    bra idle

.segment "VECTORS"
    .word idle, idle, idle, idle, reset
