@ SPDX-License-Identifier: MPL-2.0
@
@ TopEmu open 3DO boot ROM (issue #905, cuts T4 and T6 seed).
@
@ Written from docs/specs/3do-open-firmware-boot.md ("the spec" below) and the
@ hardware specifications in the repository only. No vendor source, firmware
@ disassembly or other replacement firmware was read. See README.md for what
@ is implemented and what is still owed.
@
@ Big-endian ARMv3 (ARM60), linked at the permanent ROM address 0x03000000.
@ The reset overlay shows the same bytes at address 0 (board note 1).

        .arm
        .text
        .global _start

        .equ    RES_BASE,        0x00000200     @ spec 6: service table
        .equ    LOW_KERNEL,      0x28           @ spec 5.4
        .equ    LOW_ROM_TABLE,   0x2C
        .equ    LOW_ROM_RESTART, 0x30
        .equ    LOW_VIDEO,       0x38

        .equ    MADAM,           0x03300000
        .equ    MSYSBITS,        0x04
        .equ    MSYSBITS_2M_1M,  0x29           @ board note 1

        .equ    CLIO,            0x03400000
        .equ    AUDOUT,          0x24
        .equ    CSTATBITS,       0x28
        .equ    CLR_INT0_EN,     0x4C
        .equ    CLR_INT1_EN,     0x6C
        .equ    HDELAY,          0x80
        .equ    CSTAT_DIPIRES,   0x40           @ bit 6: DIPIR reset cause
        .equ    CSTAT_NOT_KEPT,  0x70           @ cause bit 6, commands 5 and 4
        .equ    CSTAT_COLD_ACK,  0x73           @ also power-on and watchdog
        .equ    HDELAY_NTSC,     0xC6           @ spec 8.3

        .equ    KERNEL_VERSION,  0x94           @ 3DO header 0x80 + item 0x14
        .equ    KERNEL_REVISION, 0x95           @ 3DO header 0x80 + item 0x15

        .equ    LABEL_LEN,       132            @ spec 3.1
        .equ    RES_STACK_LEN,   0x800          @ spec 7.3: 2 KiB

@ ---------------------------------------------------------------------------
@ Exception vectors. Only reset is served by the ROM: the kernel installs its
@ own vectors in RAM (spec 5.4). The others stop at a known address.
@ ---------------------------------------------------------------------------
_start:
        b       reset
        b       .
        b       .
        b       .
        b       .
        b       .
        b       .
        b       .

@ Leave the overlay alias for the permanent ROM address. A DIPIR reset arrives
@ here too, so only R0-R12 may change until the cause is known (spec 7.2).
reset:
        ldr     pc, rom_entry_lit
rom_entry_lit:
        .word   rom_entry

@ ---------------------------------------------------------------------------
@ Resident part. Copied to RES_BASE at cold boot and kept for the whole
@ session (spec 6 and 7). Position independent: branches and loads inside it
@ are PC-relative, and absolute RAM addresses are link-time constants.
@ ---------------------------------------------------------------------------
        .macro  RESWORD sym
        .word   RES_BASE + (\sym - res_start)
        .endm

res_start:
        b       res_dipir               @ slot 0: DIPIR entry
        b       res_valid               @ slot 1: check signature
        b       res_valid               @ slot 2: general signature check
        b       res_default             @ slot 3: query system information
        b       res_default             @ slot 4: set system information
        b       res_zero                @ slot 5: software sector correction
        .word   11                      @ slot 6: number of slots (data)
        b       res_zero                @ slot 7: open a ROM component
        b       res_zero                @ slot 8: read a ROM component
        b       res_zero                @ slot 9: close a ROM component
        b       res_version             @ slot 10: version of the disc system

@ Slot 0 (spec 7.3, 7.4). Entered in supervisor mode with the return address
@ in R14 and the caller's status in SPSR. Result 1: good 3DO disc, continue.
@ Owed (T6): the latch decode, the digest of the booted disc and the hard
@ reset for another disc. Until then every request continues the session.
res_dipir:
        mov     r0, #1
        movs    pc, lr

@ Slots 1 and 2 (spec 6). The open ROM does not check signatures. The answer
@ is "valid" so that the disc's own system can load its files; the machine
@ identity records that nothing was authenticated.
res_valid:
        mov     r0, #1
        mov     pc, lr

@ Slots 3 and 4. 0xFFFFFFFF is "unknown tag": the kernel uses its defaults
@ (spec 6). Owed: the answers for tags 0x10001 and 0x30002, whose reply form
@ the spec does not give (U-3889).
res_default:
        mvn     r0, #0
        mov     pc, lr

@ Slot 5: the drive of the first target corrects sectors itself (spec 6).
@ Slots 7 to 9: the open ROM holds no components (U-3889 for the result).
res_zero:
        mov     r0, #0
        mov     pc, lr

@ Slot 10: (major << 8) | minor of the kernel that enter_kernel started.
res_version:
        ldr     r0, res_os_version
        mov     pc, lr

@ Word 0x30 branches here (spec 5.4): start the ROM again from cold.
res_rom_restart:
        ldr     pc, res_rom_entry_lit
res_rom_entry_lit:
        .word   rom_entry

res_os_version:
        .word   0
@ The store that ends the overlay on a DIPIR reset goes to this word, which
@ belongs to the resident part and holds nothing (spec 7.2).
res_overlay_word:
        .word   0
@ The ROM's own record table (word 0x2C): one terminator record (spec 5.4).
res_rom_table:
        .space  32
@ Boot data (spec 5.3): structure version, label pointer, device permissions.
res_boot_data:
        .word   1
        RESWORD res_label
        .word   0
res_label:
        .space  LABEL_LEN
        .balign 4
res_stack:
        .space  RES_STACK_LEN
res_end:

@ ---------------------------------------------------------------------------
@ ROM code.
@ ---------------------------------------------------------------------------
rom_entry:
        ldr     r0, clio_lit
        ldr     r1, [r0, #CSTATBITS]
        tst     r1, #CSTAT_DIPIRES
        beq     cold

@ DIPIR reset (spec 7.2). R13_svc, R14_svc and SPSR_svc are not touched.
@ Acknowledge the cause, end the overlay with a store to a word of the
@ resident part, and enter the service.
        bic     r1, r1, #CSTAT_NOT_KEPT
        str     r1, [r0, #CSTATBITS]
        ldr     r0, overlay_word_lit
        mov     r1, #0
        str     r1, [r0]
        mov     pc, #RES_BASE

cold:
        bic     r1, r1, #CSTAT_COLD_ACK
        str     r1, [r0, #CSTATBITS]
        mvn     r1, #0
        str     r1, [r0, #CLR_INT0_EN]
        str     r1, [r0, #CLR_INT1_EN]
        ldr     r1, audout_lit          @ spec 8.4
        str     r1, [r0, #AUDOUT]
        mov     r1, #HDELAY_NTSC
        str     r1, [r0, #HDELAY]
        ldr     r0, madam_lit
        mov     r1, #MSYSBITS_2M_1M     @ spec 8.1: final before the kernel
        str     r1, [r0, #MSYSBITS]

@ Copy the resident part. The first store also ends the reset overlay.
        ldr     r0, res_rom_lit
        mov     r1, #RES_BASE
        ldr     r2, res_len_lit
1:      ldr     r3, [r0], #4
        str     r3, [r1], #4
        subs    r2, r2, #4
        bne     1b

@ Low words (spec 5.4).
        mov     r0, #0
        str     r0, [r0, #LOW_KERNEL]
        ldr     r1, rom_table_lit
        str     r1, [r0, #LOW_ROM_TABLE]
        ldr     r1, restart_branch
        str     r1, [r0, #LOW_ROM_RESTART]
        str     r0, [r0, #LOW_VIDEO]    @ bit 0 clear: NTSC
        ldr     sp, stack_top_lit

@ Owed (T5): drive start, label and record table, loader, screens. Until then
@ the ROM stops here with the resident part installed.
park:
        b       park

@ ---------------------------------------------------------------------------
@ enter_kernel: R0 = address of the placed kernel image, R1 = address of the
@ helper code (0 for the old-form class, spec 4.4). The volume label is in
@ res_label and the permissions word in res_boot_data + 8. Does not return.
@
@ The boot form is one table lookup by the major version in the image header
@ (spec 5.2, U-3885). A row is: first major version it applies to, R6, and
@ what R7 points to (0: volume label, 1: boot data). Rows are ordered from
@ the newest version down, and the last row starts at 0.
@ ---------------------------------------------------------------------------
entry_forms:
        .word   24, 0x101, 1
        .word   0,  0x100, 0

        .global enter_kernel
enter_kernel:
        ldrb    r2, [r0, #KERNEL_VERSION]
        ldrb    r3, [r0, #KERNEL_REVISION]
        orr     r3, r3, r2, lsl #8
        ldr     r4, os_version_lit
        str     r3, [r4]
        adr     r4, entry_forms
1:      ldr     r5, [r4], #12
        cmp     r2, r5
        bcc     1b
        ldr     r6, [r4, #-8]
        ldr     r5, [r4, #-4]
        ldr     r7, label_lit
        cmp     r5, #0
        ldrne   r7, boot_data_lit
        mov     r5, #0
        str     r0, [r5, #LOW_KERNEL]   @ spec 5.1
        ldr     r5, clio_lit
        mvn     r4, #0
        str     r4, [r5, #CLR_INT0_EN]
        str     r4, [r5, #CLR_INT1_EN]
        mov     r8, r1
        ldr     sp, stack_top_lit       @ more than 1 KiB free (spec 5.1)
        mov     pc, r0

clio_lit:
        .word   CLIO
madam_lit:
        .word   MADAM
audout_lit:
        .word   0xC0050F0F              @ CLIO note 16
res_rom_lit:
        .word   res_start
res_len_lit:
        .word   res_end - res_start
overlay_word_lit:
        RESWORD res_overlay_word
rom_table_lit:
        RESWORD res_rom_table
stack_top_lit:
        RESWORD res_end
os_version_lit:
        RESWORD res_os_version
label_lit:
        RESWORD res_label
boot_data_lit:
        RESWORD res_boot_data
@ "b res_rom_restart" as it must read at address 0x30.
restart_branch:
        .word   0xEA000000 + ((RES_BASE + (res_rom_restart - res_start) - LOW_ROM_RESTART - 8) >> 2)
