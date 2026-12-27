@ SPDX-License-Identifier: MPL-2.0
@
@ TopEmu open 3DO boot ROM (issue #905, cuts T4 to T6).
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
        .equ    VEC_DABORT,      0x10           @ temporary abort vector during boot_disc
        .equ    LOW_ABORT_SP,    0x20
        .equ    LOW_ABORT_FN,    0x24
        .equ    LOW_KERNEL,      0x28           @ spec 5.4
        .equ    LOW_ROM_TABLE,   0x2C
        .equ    LOW_ROM_RESTART, 0x30
        .equ    LOW_VIDEO,       0x38

        .equ    MADAM,           0x03300000
        .equ    MSYSBITS,        0x04
        .equ    MCTL,            0x08
        .equ    VIDEO_GATES,     (1 << 13) | (1 << 14)  @ CLUTXEN | VSCTXEN
        .equ    MADAM_ABORT,     0x20           @ MADAM register map: clear abort bits
        .equ    MSYSBITS_2M_1M,  0x29           @ board note 1
        .equ    VDL_HEAD,        0x580          @ MADAM note 15
        .equ    FRAME,           0x300000 - 0x40000  @ spec 8.3
        .equ    FRAME_BYTES,     320 * 240 * 2
        .equ    VDL,             FRAME + FRAME_BYTES
        .equ    SPORT_COLOR,     0x03202000
        .equ    SPORT_FILL,      0x03204000
        .equ    FRAME_PAGE,      (FRAME - 0x200000) / 2048

        .equ    DRAM_END,        0x00200000     @ 2 MiB DRAM (MSYSBITS_2M_1M)
        .equ    SCRATCH_FLOOR,   0x000A0000     @ spec 4.3: lowest scratch address
        .equ    SCRATCH_LIMIT,   DRAM_END - SCRATCH_FLOOR
        .equ    BLOCK_LEN,       2048           @ spec 1: 2 KiB block
        .equ    TABLE_LIMIT,     1952           @ spec 3.2: 2048 - 64 - 32
        .equ    MAX_FRAMES,      450000         @ 100:00:00 Red Book ceiling

        .equ    CLIO,            0x03400000
        .equ    AUDOUT,          0x24
        .equ    CSTATBITS,       0x28
        .equ    WDOG,            0x2C
        .equ    VCNT,            0x34
        .equ    CLR_INT0_EN,     0x4C
        .equ    CLR_INT1_EN,     0x6C
        .equ    HDELAY,          0x80
        .equ    ADBIO,           0x84
        .equ    SET_EXP_CTL,     0x400
        .equ    EXP_RESET,       0x8000
        .equ    OLD_DPR,         0x4000
        .equ    DIPIR1,          0x410          @ CLIO note 15
        .equ    DIPIR2,          0x414
        .equ    XBUS_SEL,        0x500          @ CLIO note 12
        .equ    XBUS_POLL,       0x540
        .equ    XBUS_CMD,        0x580
        .equ    XBUS_DATA,       0x5C0
        .equ    CSTAT_DIPIRES,   0x40           @ bit 6: DIPIR reset cause
        .equ    CSTAT_DIPIR_REQ, 0x30           @ SOFTRES | CLRDIP
        .equ    CSTAT_NOT_KEPT,  0x70           @ cause bit 6, commands 5 and 4
        .equ    CSTAT_COLD_ACK,  0x73           @ also power-on and watchdog
        .equ    HDELAY_NTSC,     0xC6           @ spec 8.3

        .equ    POLL_RESET,      0x08
        .equ    POLL_STAT_VALID, 0x10           @ drive.rs register map
        .equ    POLL_DATA_VALID, 0x20
        .equ    POLL_MEDIA,      0x80
        .equ    MEI_DOOR_DISC,   0xC0           @ door closed | disc present
        .equ    MEI_SPINDLE,     0x20
        .equ    MEI_ERROR,       0x10
        .equ    MEI_READY,       0x01
        @ Bounded empty-poll iteration budget (65,536 iterations): ~0.84 s
        @ status poll / ~1.21 s empty data poll under reset SLTIME = 0, and
        @ ~301-427 ms at fastest programmable ROM timing.
        .equ    POLL_TIMEOUT,    0x00010000

        .equ    BOOT_NO_DISC,      1            @ spec 3.4: no disc / door open / drive error
        .equ    BOOT_NOT_3DO_DISC, 2            @ spec 3.4: audio / multi-track / multisession
        .equ    BOOT_BAD_LABEL,    3            @ spec 3.1: label missing or invalid
        .equ    BOOT_BAD_TABLE,    4            @ spec 3.2: boot record table invalid
        .equ    BOOT_MISSING_COMP, 5            @ spec 3.3: missing 0x07 or 0x10/0x0F
        .equ    BOOT_BAD_COMP,     6            @ spec 4.7: record range or read failure
        .equ    BOOT_LOAD_FAILED,  7            @ spec 4.7: load_system rejected components

        .equ    KERNEL_VERSION,  0x94           @ 3DO header 0x80 + item 0x14
        .equ    KERNEL_REVISION, 0x95           @ 3DO header 0x80 + item 0x15

        .equ    KERNEL_FLAGS,    0xA4           @ spec 4.2
        .equ    LAUNCHED,        0x08
        .equ    RUN_NO_DISC,     0x10
        .equ    ACCEPT_DATA,     0x20
        .equ    DATA_FLAGS,      0x01 | 0x04    @ both documented formats (U-3888)
        .equ    LABEL_LEN,       132            @ spec 3.1

        .equ    TRAILER_LEN,     64             @ spec 4.1: signature trailer
        .equ    AIF_RELOC,       0x04
        .equ    AIF_RO,          0x14
        .equ    AIF_RW,          0x18
        .equ    AIF_ZI,          0x20
        .equ    FILE_STACK,      0xA8
        .equ    FILE_NAME,       0xC0
        .equ    DRAM_PAGE,       0x8000         @ spec 4.3: 2 MiB / 64
        .equ    MEM_LIMIT,       0x100000       @ spec 4.7: below 1 MiB
        .equ    KERNEL_STACKS,   0x2800         @ spec 5.1: reserve 10 KiB

@ One entry of the loader's file table, in placement order: helper code,
@ kernel, operator, filesystem.
        .equ    F_SRC,           0              @ stored image, 0: no such file
        .equ    F_SIZE,          4              @ stored size in bytes
        .equ    F_ADDR,          8              @ stored address, then lowest address used
        .equ    F_MEM,           12             @ memory size (spec 4.2)
        .equ    F_DEST,          16             @ where it is placed
        .equ    F_ZEND,          20             @ clear from the file's end to here
        .equ    F_LEN,           24
        .equ    KERNEL,          F_LEN
        .equ    OPERATOR,        2 * F_LEN
        .equ    FILESYSTEM,      3 * F_LEN
        .equ    RES_STACK_LEN,   0x800          @ spec 7.3: 2 KiB

@ Stack frame of boot_disc.
        .equ    BD_REPLY,        0              @ 32 bytes: MEI reply buffer
        .equ    BD_LEAD_OUT,     32             @ absolute lead-out frame
        .equ    BD_FIRST,        36             @ track 1 start frame
        .equ    BD_TABLE_FRAME,  40             @ label_frame + 1
        .equ    BD_VOL_BLOCKS,   44             @ volume block count (label +0x50)
        .equ    BD_OS_OFF,       48             @ record 0x07 block offset from table
        .equ    BD_OS_SIZE,      52             @ record 0x07 byte size
        .equ    BD_OS_BLOCKS,    56             @ ceil(os_size / 2048)
        .equ    BD_H10_OFF,      60             @ record 0x10 block offset from table
        .equ    BD_H10_SIZE,     64             @ record 0x10 byte size
        .equ    BD_H10_BLOCKS,   68             @ ceil(h10_size / 2048)
        .equ    BD_FLAGS,        72             @ b0: 0x07, b1: 0x10, b2: 0x0F, b3: 0x17
        .equ    BD_PERM,         76             @ device permissions from record 0x17
        .equ    BD_FRAME,        80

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
        b       res_query               @ slot 3: query system information
        b       res_default             @ slot 4: set system information
        b       res_zero                @ slot 5: software sector correction
        .word   11                      @ slot 6: number of slots (data)
        b       res_zero                @ slot 7: open a ROM component
        b       res_zero                @ slot 8: read a ROM component
        b       res_zero                @ slot 9: close a ROM component
        b       res_version             @ slot 10: version of the disc system

@ Slot 0 (spec 7.3). The reader is shared with cold boot in permanent ROM.
res_dipir:
        ldr     pc, res_dipir_lit
res_dipir_lit:
        .word   warm_dipir

@ Slots 1 and 2 (spec 6). The open ROM does not check signatures. The answer
@ is "valid" so that the disc's own system can load its files; the machine
@ identity records that nothing was authenticated.
res_valid:
        mov     r0, #1
        mov     pc, lr

@ Slot 3 (spec 6): tag in R0, and the answer in R0. Two tags get an answer of
@ this ROM: the field frequency is 60, and there is no ROM filesystem (0 is a
@ real answer here). Neither writes the buffer. Only R0 changes.
res_query:
        sub     r0, r0, #0x10000
        cmp     r0, #1                  @ tag 0x10001: field frequency
        moveq   r0, #60
        moveq   pc, lr
        sub     r0, r0, #0x20000
        cmp     r0, #2                  @ tag 0x30002: ROM filesystem
        moveq   r0, #0
        moveq   pc, lr
@ Every other tag, and slot 4: 0xFFFFFFFF is "unknown tag", and the kernel
@ uses its default (spec 6).
res_default:
        mvn     r0, #0
        mov     pc, lr

@ Slot 5: the drive of the first target corrects sectors itself (spec 6).
@ Slots 7 to 9: the open ROM holds no components, and 0 says so (spec 6).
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
res_digest:
        .word   0
res_abort_fn:
        .word   warm_abort
res_sector:
        .space  BLOCK_LEN
res_stack:
        @ The descending stack needs no initializer in the image.
        .equ    res_end, res_stack + RES_STACK_LEN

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
        bl      setup_display
        bl      boot_disc

@ Only a refused boot returns. Keep the kernel's display blank on success.
refusal:
        b       show_status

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

@ ---------------------------------------------------------------------------
@ load_system: place the system components that the caller read from the disc
@ and enter the kernel (spec 4 and 5).
@
@   R0  component 0x07 as stored: 8-byte header, file list, 64-byte trailer
@   R1  its size in bytes, as in the record
@   R2  component 0x10, or 0 for the old-form class (spec 4.4)
@   R3  its size in bytes
@   R4  lowest address that the caller's scratch area uses. Every placed file
@       must end at or below it, so a copy never overwrites what is still to
@       be copied.
@
@ Does not return when the system is entered. Returns R0 = 1 when a
@ structural check of spec 4.7 fails (nothing was copied then), or R0 = 2
@ if POLL_MEDIA latched before kernel entry (spec 8.2).
@ Owed: error codes per check.
@ The stock loader chooses its own addresses for a relocatable kernel; this
@ ROM does not, because the stored ones hold on every surveyed disc (spec 4.3).
@ ---------------------------------------------------------------------------
        .global load_system
load_system:
        stmfd   sp!, {r4-r11, lr}
        sub     sp, sp, #4 * F_LEN
        mov     r8, sp                  @ file table
        mov     r9, r0
        mov     r10, r1
        mov     r11, r4
        mov     r0, #0
        mov     r1, #4 * F_LEN
1:      subs    r1, r1, #4
        str     r0, [r8, r1]
        bne     1b

@ Helper code: one file, then a zero word (spec 4.1).
        cmp     r2, #0
        beq     2f
        cmp     r3, #TRAILER_LEN + 12
        bcc     load_bad
        add     r0, r2, #8
        add     r1, r2, r3
        sub     r1, r1, #TRAILER_LEN
        mov     r2, r8
        bl      parse_file
        cmp     r3, #0
        bne     load_bad
        add     r3, r0, #4
        cmp     r3, r1
        bhi     load_bad
        ldr     r3, [r0]
        cmp     r3, #0
        bne     load_bad

@ Operating system: exactly kernel, operator, filesystem, then a zero word.
2:      cmp     r10, #TRAILER_LEN + 12
        bcc     load_bad
        add     r0, r9, #8
        add     r1, r9, r10
        sub     r1, r1, #TRAILER_LEN
        add     r2, r8, #KERNEL
        mov     r7, #3
3:      bl      parse_file
        cmp     r3, #0
        bne     load_bad
        add     r2, r2, #F_LEN
        subs    r7, r7, #1
        bne     3b
        add     r3, r0, #4
        cmp     r3, r1
        bhi     load_bad
        ldr     r3, [r0]
        cmp     r3, #0
        bne     load_bad

@ Without helper code only a kernel 0.0 may be started (spec 4.4, U-3887).
        ldr     r0, [r8, #KERNEL + F_SRC]
        ldr     r1, [r8, #F_SRC]
        cmp     r1, #0
        bne     15f
        ldrb    r1, [r0, #KERNEL_VERSION]
        ldrb    r2, [r0, #KERNEL_REVISION]
        orr     r1, r1, r2
        cmp     r1, #0
        bne     load_bad
15:

@ Every file goes to the address stored in front of it (spec 4.3), for fixed
@ and relocatable kernels alike. F_ADDR then becomes the lowest address the
@ file needs: its start, and for the kernel 10 KiB less, the room of the
@ stacks that the kernel puts directly below its image (spec 5.1).
        mov     r2, r8
        mov     r7, #4
4:      ldr     r0, [r2, #F_ADDR]
        ldr     r1, [r2, #F_MEM]
        str     r0, [r2, #F_DEST]
        add     r1, r0, r1
        str     r1, [r2, #F_ZEND]
        add     r2, r2, #F_LEN
        subs    r7, r7, #1
        bne     4b
        ldr     r0, [r8, #KERNEL + F_DEST]
        subs    r0, r0, #KERNEL_STACKS
        bcc     load_bad
        str     r0, [r8, #KERNEL + F_ADDR]

@ Every file word aligned, above the resident part and below the scratch area.
        mov     r2, r8
        mov     r7, #4
5:      ldr     r0, [r2, #F_SRC]
        cmp     r0, #0
        beq     6f
        ldr     r0, [r2, #F_ADDR]
        ldr     r1, stack_top_lit
        cmp     r0, r1
        bcc     load_bad
        ldr     r0, [r2, #F_DEST]
        tst     r0, #3
        bne     load_bad
        cmp     r0, r11
        bhi     load_bad
        ldr     r1, [r2, #F_MEM]
        add     r1, r0, r1
        cmp     r1, r11
        bhi     load_bad
6:      add     r2, r2, #F_LEN
        subs    r7, r7, #1
        bne     5b

@ No two files overlap, the kernel's stack room included.
        mov     r2, r8
        mov     r7, #3
7:      add     r3, r2, #F_LEN
        mov     r6, r7
8:      ldr     r0, [r2, #F_SRC]
        ldr     r1, [r3, #F_SRC]
        cmp     r0, #0
        cmpne   r1, #0
        beq     9f
        ldr     r0, [r2, #F_ADDR]
        ldr     r1, [r3, #F_ADDR]
        ldr     r4, [r3, #F_DEST]
        ldr     r5, [r3, #F_MEM]
        add     r4, r4, r5
        cmp     r0, r4
        bcs     9f
        ldr     r4, [r2, #F_DEST]
        ldr     r5, [r2, #F_MEM]
        add     r4, r4, r5
        cmp     r1, r4
        bcc     load_bad
9:      add     r3, r3, #F_LEN
        subs    r6, r6, #1
        bne     8b
        add     r2, r2, #F_LEN
        subs    r7, r7, #1
        bne     7b

@ A fixed kernel (NOP) has no name requirement. A relocatable one (BL)
@ searches forwards at DRAM page boundaries (spec 4.2, 4.3, 4.7). Check
@ what it will find before writing even the helper. Reject other encodings.
        ldr     r0, [r8, #KERNEL + F_SRC]
        ldr     r1, [r0, #AIF_RELOC]
        ldr     r2, fixed_nop
        cmp     r1, r2
        beq     names_done
        cmp     r1, #0xF0000000         @ NV is not a call
        bcs     load_bad
        and     r1, r1, #0x0F000000
        cmp     r1, #0x0B000000
        bne     load_bad

@ Only memory below the relocatable kernel stays reserved for the session
@ (spec 4.3, 5.4). Keep the helper below its stacks, outside the area that
@ the kernel can reclaim. An absent helper has a zero end address.
        ldr     r3, [r8, #F_ZEND]
        ldr     r4, [r8, #KERNEL + F_ADDR]
        cmp     r3, r4
        bhi     load_bad

@ The ranges already do not overlap. On aligned pages the operator must
@ follow the kernel, and the filesystem must leave room for the operator's
@ stack as well. Compare the available gap to avoid adding an unchecked size.
        ldr     r3, [r8, #OPERATOR + F_DEST]
        ldr     r4, [r8, #FILESYSTEM + F_DEST]
        orr     r5, r3, r4
        mov     r6, #DRAM_PAGE
        sub     r6, r6, #1
        tst     r5, r6
        bne     load_bad
        ldr     r5, [r8, #KERNEL + F_ZEND]
        cmp     r3, r5
        bcc     load_bad
        ldr     r5, [r8, #OPERATOR + F_ZEND]
        subs    r4, r4, r5
        bcc     load_bad
        ldr     r0, [r8, #OPERATOR + F_SRC]
        ldr     r5, [r0, #FILE_STACK]
        cmp     r4, r5
        bcc     load_bad
        adr     r1, operator_name
        bl      match_name
        bne     load_bad
        ldr     r0, [r8, #FILESYSTEM + F_SRC]
        adr     r1, filesystem_name
        bl      match_name
        bne     load_bad
names_done:

@ Clear the gaps in address order (spec 4.3): each file is cleared from its
@ stored end to the start of the nearest file above it. The highest file keeps
@ the end of its memory size.
        mov     r2, r8
        mov     r7, #4
16:     ldr     r0, [r2, #F_SRC]
        cmp     r0, #0
        beq     19f
        ldr     r0, [r2, #F_DEST]
        mvn     r4, #0
        mov     r3, r8
        mov     r6, #4
17:     ldr     r1, [r3, #F_SRC]
        cmp     r1, #0
        beq     18f
        ldr     r1, [r3, #F_DEST]
        cmp     r1, r0
        bls     18f
        cmp     r1, r4
        movcc   r4, r1
18:     add     r3, r3, #F_LEN
        subs    r6, r6, #1
        bne     17b
        cmn     r4, #1
        strne   r4, [r2, #F_ZEND]
19:     add     r2, r2, #F_LEN
        subs    r7, r7, #1
        bne     16b

@ Copy each stored file and clear what follows it.
        mov     r2, r8
        mov     r7, #4
10:     ldr     r0, [r2, #F_SRC]
        cmp     r0, #0
        beq     13f
        ldr     r1, [r2, #F_DEST]
        ldr     r3, [r2, #F_SIZE]
11:     ldr     r4, [r0], #4
        str     r4, [r1], #4
        subs    r3, r3, #4
        bne     11b
        ldr     r3, [r2, #F_ZEND]
        mov     r4, #0
12:     cmp     r1, r3
        strcc   r4, [r1], #4
        bcc     12b
13:     add     r2, r2, #F_LEN
        subs    r7, r7, #1
        bne     10b

        ldr     r2, clio_lit
        ldr     r3, [r2, #XBUS_POLL]
        tst     r3, #POLL_MEDIA
        bne     load_media
        ldr     r0, [r8, #KERNEL + F_DEST]
        ldr     r1, [r8, #F_SRC]
        cmp     r1, #0
        ldrne   r1, [r8, #F_DEST]
        b       enter_kernel

load_bad:
        mov     r0, #1
        b       load_ret
load_media:
        mov     r0, #2
load_ret:
        add     sp, sp, #4 * F_LEN
        ldmfd   sp!, {r4-r11, pc}

@ parse_file: R0 = a file of the list (address word, size word, image),
@ R1 = end of the payload, R2 = table entry to fill. Returns R0 = the next
@ file and R3 = 0, or R3 = 1 when a check fails. Keeps R1, R2 and R6-R11.
parse_file:
        add     r3, r0, #8
        cmp     r3, r1
        bhi     14f
        ldr     r12, [r0]
        cmp     r12, #0
        beq     14f
        str     r12, [r2, #F_ADDR]
        ldr     r12, [r0, #4]
        cmp     r12, #256               @ two 128-byte headers
        bcc     14f
        tst     r12, #3
        bne     14f
        sub     r0, r1, r3
        cmp     r12, r0
        bhi     14f
        str     r3, [r2, #F_SRC]
        str     r12, [r2, #F_SIZE]
        @ Memory size: three header sizes, each and their sum below 1 MiB.
        mov     r5, #MEM_LIMIT
        ldr     r0, [r3, #AIF_RO]
        cmp     r0, r5
        ldrcc   r4, [r3, #AIF_RW]
        cmpcc   r4, r5
        addcc   r0, r0, r4
        ldrcc   r4, [r3, #AIF_ZI]
        cmpcc   r4, r5
        addcc   r0, r0, r4
        cmpcc   r0, r5
        bcs     14f
        cmp     r0, r12                 @ not smaller than the stored file
        bcc     14f
        str     r0, [r2, #F_MEM]
        add     r0, r3, r12
        mov     r3, #0
        mov     pc, lr
14:     mov     r3, #1
        mov     pc, lr

clio_lit:
        .word   CLIO
madam_lit:
        .word   MADAM
audout_lit:
        .word   0xC0050F0F              @ CLIO note 16
res_rom_lit:
        .word   res_start
res_len_lit:
        .word   res_stack - res_start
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

@ R0 = stored image, R1 = lowercase ASCII name. Return Z set on an exact
@ case-insensitive match. The ROM strings bound the reads to at most 11 of
@ the 32 name bytes, including the NUL. Never fold the terminator.
match_name:
        add     r0, r0, #FILE_NAME
1:      ldrb    r2, [r0], #1
        ldrb    r3, [r1], #1
        cmp     r3, #0
        orrne   r2, r2, #0x20
        cmp     r2, r3
        movne   pc, lr
        cmp     r3, #0
        bne     1b
        mov     pc, lr
fixed_nop:
        .word   0xE1A00000
operator_name:
        .asciz  "operator"
        .balign 4
filesystem_name:
        .asciz  "filesystem"
        .balign 4

@ Spec 8.3. Clear just the message buffer using MADAM's 2 KiB SPORT flash
@ writes (note 14). Publish the head only once the entire list is in VRAM.
@ Leave the transfer gates at reset. Portfolio turns them on itself.
setup_display:
        ldr     r0, sport_color_lit
        mov     r1, #0
        str     r1, [r0]
        ldr     r0, sport_fill_lit
        mvn     r1, #0                  @ all bits of each word
        mov     r2, #FRAME_BYTES / 2048
1:      str     r1, [r0], #4
        subs    r2, r2, #1
        bne     1b
        adr     r0, display_list
        ldr     r1, vdl_lit
        mov     r2, #display_end - display_list
2:      ldr     r3, [r0], #4
        str     r3, [r1], #4
        subs    r2, r2, #4
        bne     2b
        ldr     r0, madam_lit
        ldr     r1, vdl_lit
        str     r1, [r0, #VDL_HEAD]
        mov     pc, lr
sport_color_lit:
        .word   SPORT_COLOR
sport_fill_lit:
        .word   SPORT_FILL + 4 * FRAME_PAGE
vdl_lit:
        .word   VDL

@ Our NTSC list (MADAM notes 15-16, CLIO note 11). The first 16 lines
@ leave the bitmap off through the kernel's SPORT window. Set a black
@ background, take blue bit 0 from the pixel, and expand RGB555 linearly.
display_list:
        .word   (34 << 9) | 16, FRAME, FRAME, VDL + (active - display_list)
        .word   0xE0000000, 0xC0000020
        .set    pen, 0
        .rept   32
        .word   (pen << 24) | (((pen << 3) | (pen >> 2)) * 0x010101)
        .set    pen, pen + 1
        .endr
@ Load both pointers. Bitmap DMA walks 320 words per row pair for 240
@ lines, then a self-linked blank entry holds until the next field.
@ Each entry needs commands even if all it does is change DMA (note 15).
active:
        .word   (1 << 21) | (3 << 15) | (2 << 9) | 240
        .word   FRAME, FRAME, VDL + (blank - display_list)
        .word   0xE1000000, 0xE1000000
blank:
        .word   (2 << 9), FRAME, FRAME, VDL + (blank - display_list)
        .word   0xE1000000, 0xE1000000
display_end:

label_offsets:
        .word   0, 225, 0, 225 + 32786
cmd_read_id:
        .byte   0x83, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00
cmd_spin_up:
        .byte   0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00
cmd_mode_2k:
        .byte   0x09, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00
cmd_mode_2x:
        .byte   0x09, 0x03, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00
cmd_disc_data:
        .byte   0x8B, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00
cmd_toc_t1:
        .byte   0x8C, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00
cmd_session:
        .byte   0x8D, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00

@ ---------------------------------------------------------------------------
@ boot_disc: polled XBUS MEI CD-ROM boot path (spec 3, 4.1, 4.4, 4.7, 5.3,
@ 8.2). Clears the cold media-access latch through DIPIR, validates the disc
@ class, searches for the OperaFS volume label, parses the boot record table,
@ reads the system components into upper DRAM scratch space and enters
@ load_system.
@
@ Does not return when the system is entered. Returns a BOOT_* reason code
@ in R0 when no disc is present or any check fails. For BOOT_MISSING_COMP,
@ R1 distinguishes a missing OS (0) from a missing helper (1).
@ ---------------------------------------------------------------------------
        .global boot_disc
boot_disc:
        stmfd   sp!, {r4-r11, lr}
        sub     sp, sp, #BD_FRAME
        @ Install a temporary RAM data-abort handler for CLIOT faults if media
        @ changes mid-command (bus.rs / CLIO note 15). Restored on exit.
        mov     r0, #0
        str     sp, [r0, #LOW_ABORT_SP]
        ldr     r1, bd_abort_fn_lit
        str     r1, [r0, #LOW_ABORT_FN]
        ldr     r1, bd_abort_vec_lit
        str     r1, [r0, #VEC_DABORT]
        ldr     r11, bd_clio_lit

@ Select internal drive (unit 0). Clear any active DIPIR latch first, then
@ acknowledge a pending media-access flag (drive note 2, CLIO note 15) and
@ cycle SOFTRES | CLRDIP so CMDSTAT and DATA are unblocked on unit 0.
        mov     r0, #0
        str     r0, [r11, #XBUS_SEL]
        ldr     r0, [r11, #DIPIR1]
        ldr     r1, [r11, #DIPIR2]
        orr     r0, r0, r1
        tst     r0, #0x8000
        beq     bd_check_mda
        mov     r0, #CSTAT_DIPIR_REQ
        str     r0, [r11, #CSTATBITS]
        nop
        nop
        nop
        nop
        ldr     r11, bd_clio_lit
        mov     r0, #0
        str     r0, [r11, #XBUS_SEL]
bd_check_mda:
        ldr     r0, [r11, #XBUS_POLL]
        tst     r0, #POLL_MEDIA
        beq     bd_probe
        mov     r0, #POLL_MEDIA
        str     r0, [r11, #XBUS_POLL]
        mov     r0, #CSTAT_DIPIR_REQ
        str     r0, [r11, #CSTATBITS]
        nop
        nop
        nop
        nop
        ldr     r11, bd_clio_lit
        mov     r0, #0
        str     r0, [r11, #XBUS_SEL]
        b       bd_probe

@ Both callers supply a BD_FRAME on their own stacks and CLIO in R11.
@ R8 = 0 for cold boot, nonzero for warm (LAUNCHED skips the table).
@ Return a BOOT_* reason or 0 in R0, and 1 in R1 only for transport errors.
@ On success R6 points at the last sector, R7 holds the component mask and
@ R9 the digest when the table was read. R10 holds the return address.
read_metadata:
        mov     r10, lr
@ Identify drive and check door closed + disc present (spec 3.4).
        adr     r0, cmd_read_id
        add     r1, sp, #BD_REPLY
        mov     r2, #12
        bl      mei_cmd
        cmp     r0, #0
        bne     rd_io_error
        and     r2, r1, #MEI_DOOR_DISC
        cmp     r2, #MEI_DOOR_DISC
        bne     rd_empty
        tst     r1, #MEI_SPINDLE
        bne     bd_set_mode
        adr     r0, cmd_spin_up
        add     r1, sp, #BD_REPLY
        mov     r2, #2
        bl      mei_cmd
        cmp     r0, #0
        bne     rd_io_error
        tst     r1, #MEI_SPINDLE
        beq     rd_io_error

@ Configure 2048-byte Mode 1 cooked blocks and double speed (spec 8.2).
bd_set_mode:
        adr     r0, cmd_mode_2k
        add     r1, sp, #BD_REPLY
        mov     r2, #2
        bl      mei_cmd
        cmp     r0, #0
        bne     rd_io_error
        adr     r0, cmd_mode_2x
        add     r1, sp, #BD_REPLY
        mov     r2, #2
        bl      mei_cmd
        cmp     r0, #0
        bne     rd_io_error

@ Disc class checks (spec 3.4): disc type 0, single track 1, data track,
@ single session.
        adr     r0, cmd_disc_data
        add     r1, sp, #BD_REPLY
        mov     r2, #8
        bl      mei_cmd
        cmp     r0, #0
        bne     rd_io_error
        add     r4, sp, #BD_REPLY
        ldrb    r0, [r4, #1]            @ disc type
        cmp     r0, #0
        bne     rd_not_3do
        ldrb    r0, [r4, #2]            @ first track
        cmp     r0, #1
        bne     rd_not_3do
        ldrb    r0, [r4, #3]            @ last track
        cmp     r0, #1
        bne     rd_not_3do
        ldrb    r0, [r4, #4]            @ lead-out M
        ldrb    r1, [r4, #5]            @ lead-out S
        ldrb    r2, [r4, #6]            @ lead-out F
        bl      msf_to_frame
        cmp     r3, #0
        bne     rd_not_3do
        str     r0, [sp, #BD_LEAD_OUT]

        adr     r0, cmd_toc_t1
        add     r1, sp, #BD_REPLY
        mov     r2, #10
        bl      mei_cmd
        cmp     r0, #0
        bne     rd_io_error
        add     r4, sp, #BD_REPLY
        ldrb    r0, [r4, #3]            @ track number
        cmp     r0, #1
        bne     rd_not_3do
        ldrb    r0, [r4, #2]            @ ADR/control (bit 2: data track)
        tst     r0, #0x04
        beq     rd_not_3do
        ldrb    r0, [r4, #5]            @ track 1 start M
        ldrb    r1, [r4, #6]            @ track 1 start S
        ldrb    r2, [r4, #7]            @ track 1 start F
        bl      msf_to_frame
        cmp     r3, #0
        bne     rd_not_3do
        ldr     r1, [sp, #BD_LEAD_OUT]
        cmp     r0, r1
        bcs     rd_not_3do
        str     r0, [sp, #BD_FIRST]

        adr     r0, cmd_session
        add     r1, sp, #BD_REPLY
        mov     r2, #8
        bl      mei_cmd
        cmp     r0, #0
        bne     rd_io_error
        add     r4, sp, #BD_REPLY
        ldrb    r0, [r4, #1]            @ validity bit 7: multisession
        tst     r0, #0x80
        bne     rd_not_3do

@ Volume label search (spec 3.1): First, First + 225, First, First + 225 +
@ 32786. Only a read error advances to the next position; media change or
@ poll timeout stops immediately.
        mov     r4, #0
        adr     r7, label_offsets
bd_lbl_search:
        ldr     r0, [sp, #BD_FIRST]
        ldr     r1, [r7, r4, lsl #2]
        add     r5, r0, r1              @ candidate label frame
        mov     r0, r5
        mov     r1, #1
        ldr     r2, bd_sector_buf_lit
        bl      read_blocks
        cmp     r0, #0
        beq     bd_check_label
        cmp     r0, #2
        beq     rd_io_error
        add     r4, r4, #1
        cmp     r4, #4
        bcc     bd_lbl_search
        mov     r0, #BOOT_BAD_LABEL
        b       rd_retry

@ Validate the first readable candidate: type 1, five 0x5A sync bytes,
@ structure version 1, 2048-byte blocks, volume block count >= 2.
bd_check_label:
        ldr     r6, bd_sector_buf_lit
        ldrb    r0, [r6, #0]
        cmp     r0, #1
        bne     rd_bad_label
        mov     r1, #1
1:      ldrb    r0, [r6, r1]
        cmp     r0, #0x5A
        bne     rd_bad_label
        add     r1, r1, #1
        cmp     r1, #6
        bne     1b
        ldrb    r0, [r6, #6]
        cmp     r0, #1
        bne     rd_bad_label
        ldr     r0, [r6, #0x4C]
        cmp     r0, #BLOCK_LEN
        bne     rd_bad_label
        ldr     r0, [r6, #0x50]
        cmp     r0, #2
        bcc     rd_bad_label
        str     r0, [sp, #BD_VOL_BLOCKS]

@ A launched application needs only the validated volume flags. Otherwise
@ start the digest before the next read reuses the sector buffer. Publish
@ the label to the kernel only on cold boot (spec 5.4).
        tst     r8, #LAUNCHED
        bne     rd_success
        ldr     r9, digest_basis
        mov     r0, r6
        mov     r1, #LABEL_LEN
        bl      digest_bytes
        cmp     r8, #0
        bne     rd_table
        ldr     r1, bd_label_lit
        mov     r2, #LABEL_LEN
2:      ldr     r3, [r6], #4
        str     r3, [r1], #4
        subs    r2, r2, #4
        bne     2b
rd_table:
        add     r5, r5, #1              @ boot record table frame
        str     r5, [sp, #BD_TABLE_FRAME]

@ Read and parse the boot record table at label_frame + 1 (spec 3.2, 3.3).
        mov     r0, r5
        mov     r1, #1
        ldr     r2, bd_sector_buf_lit
        bl      read_blocks
        cmp     r0, #2
        beq     rd_io_error
        cmp     r0, #0
        movne   r0, #BOOT_BAD_TABLE
        bne     rd_retry

        mov     r1, #0
        str     r1, [sp, #BD_OS_OFF]
        str     r1, [sp, #BD_OS_SIZE]
        str     r1, [sp, #BD_OS_BLOCKS]
        str     r1, [sp, #BD_H10_OFF]
        str     r1, [sp, #BD_H10_SIZE]
        str     r1, [sp, #BD_H10_BLOCKS]
        str     r1, [sp, #BD_PERM]

        ldr     r6, bd_sector_buf_lit
        mov     r4, #0                  @ byte offset into table
        mov     r7, #0                  @ found mask
bd_tbl_loop:
        cmp     r4, #TABLE_LIMIT        @ 1952 bytes without terminator
        bcs     rd_bad_table
        add     r5, r6, r4
        ldrb    r0, [r5, #0]            @ subsystem
        cmp     r0, #0
        beq     bd_tbl_end
        cmp     r0, #0x0F               @ disc record
        bne     bd_tbl_next
        ldrb    r1, [r5, #1]            @ component type
        cmp     r1, #0x07
        bne     1f
        tst     r7, #1
        bne     bd_tbl_next
        orr     r7, r7, #1
        ldr     r2, [r5, #8]
        ldr     r3, [r5, #12]
        str     r2, [sp, #BD_OS_OFF]
        str     r3, [sp, #BD_OS_SIZE]
        b       bd_tbl_next
1:      cmp     r1, #0x10
        bne     2f
        tst     r7, #2
        bne     bd_tbl_next
        orr     r7, r7, #2
        ldr     r2, [r5, #8]
        ldr     r3, [r5, #12]
        str     r2, [sp, #BD_H10_OFF]
        str     r3, [sp, #BD_H10_SIZE]
        b       bd_tbl_next
2:      cmp     r1, #0x0F
        bne     3f
        orr     r7, r7, #4
        b       bd_tbl_next
3:      cmp     r1, #0x17
        bne     bd_tbl_next
        tst     r7, #8
        bne     bd_tbl_next
        orr     r7, r7, #8
        ldr     r2, [r5, #16]           @ first extra word: permissions (spec 5.3)
        str     r2, [sp, #BD_PERM]
bd_tbl_next:
        add     r4, r4, #32
        b       bd_tbl_loop

bd_tbl_end:
        cmp     r4, #64                 @ fewer than two records before terminator
        bcc     rd_bad_table
        str     r7, [sp, #BD_FLAGS]
        mov     r0, r6
        add     r1, r4, #32             @ through the terminator, no signature
        bl      digest_bytes
rd_success:
        mov     r0, #0
        b       rd_return
rd_empty:
        mov     r0, #BOOT_NO_DISC
        b       rd_return
rd_not_3do:
        mov     r0, #BOOT_NOT_3DO_DISC
        b       rd_return
rd_bad_label:
        mov     r0, #BOOT_BAD_LABEL
        b       rd_return
rd_bad_table:
        mov     r0, #BOOT_BAD_TABLE
rd_return:
        mov     r1, #0
        mov     pc, r10
rd_io_error:
        mov     r0, #BOOT_NO_DISC
rd_retry:
        mov     r1, #1
        mov     pc, r10

@ Incremental FNV-1a over R1 bytes at R0. R9 carries the disc fingerprint
@ between sectors. This is a change detector, never authentication.
digest_bytes:
        ldr     r2, digest_prime
1:      ldrb    r3, [r0], #1
        eor     r3, r3, r9
        mul     r9, r3, r2
        subs    r1, r1, #1
        bne     1b
        mov     pc, lr
digest_basis:
        .word   0x811C9DC5
digest_prime:
        .word   0x01000193

bd_probe:
        mov     r8, #0
        bl      read_metadata
        cmp     r0, #0
        bne     bd_return
        tst     r7, #1                  @ 0x07 required
        beq     bd_missing_comp
        tst     r7, #6                  @ 0x10 or 0x0F required
        beq     bd_missing_comp
        ldr     r0, bd_digest_lit
        str     r9, [r0]

@ Bound component offsets and sizes against both the volume block count and
@ the disc lead-out, without overflow (spec 4.7).
        ldr     r0, [sp, #BD_TABLE_FRAME]
        ldr     r1, [sp, #BD_FIRST]
        sub     r0, r0, r1              @ table offset from volume start
        ldr     r1, [sp, #BD_VOL_BLOCKS]
        cmp     r0, r1
        bcs     bd_bad_comp
        sub     r4, r1, r0              @ volume blocks from table_frame
        ldr     r0, [sp, #BD_LEAD_OUT]
        ldr     r1, [sp, #BD_TABLE_FRAME]
        cmp     r1, r0
        bcs     bd_bad_comp
        sub     r5, r0, r1              @ disc frames from table_frame
        cmp     r5, r4
        movcc   r4, r5
        mov     r9, r4                  @ max remaining blocks from table_frame

        ldr     r0, [sp, #BD_OS_OFF]
        ldr     r1, [sp, #BD_OS_SIZE]
        mov     r2, r9
        bl      check_comp_range
        cmp     r0, #0
        beq     bd_bad_comp
        str     r0, [sp, #BD_OS_BLOCKS]

        ldr     r7, [sp, #BD_FLAGS]
        tst     r7, #2
        beq     bd_place_scratch
        ldr     r0, [sp, #BD_H10_OFF]
        ldr     r1, [sp, #BD_H10_SIZE]
        mov     r2, r9
        bl      check_comp_range
        cmp     r0, #0
        beq     bd_bad_comp
        str     r0, [sp, #BD_H10_BLOCKS]

@ Place both components top-down from DRAM_END so scratch_low stays as high
@ as possible while remaining at or above SCRATCH_FLOOR (spec 4.3).
bd_place_scratch:
        ldr     r4, [sp, #BD_OS_BLOCKS]
        ldr     r5, [sp, #BD_H10_BLOCKS]
        add     r6, r4, r5
        mov     r6, r6, lsl #11
        cmp     r6, #SCRATCH_LIMIT
        bhi     bd_bad_comp
        mov     r8, #DRAM_END
        sub     r8, r8, r6              @ scratch_low = os_dest

        ldr     r0, [sp, #BD_TABLE_FRAME]
        ldr     r1, [sp, #BD_OS_OFF]
        add     r0, r0, r1
        mov     r1, r4
        mov     r2, r8
        bl      read_blocks
        cmp     r0, #2
        beq     bd_no_disc
        cmp     r0, #0
        bne     bd_bad_comp

        mov     r10, #0                 @ helper_dest (0 for 0x0F-only class)
        cmp     r5, #0
        beq     bd_enter_loader
        add     r10, r8, r4, lsl #11
        ldr     r0, [sp, #BD_TABLE_FRAME]
        ldr     r1, [sp, #BD_H10_OFF]
        add     r0, r0, r1
        mov     r1, r5
        mov     r2, r10
        bl      read_blocks
        cmp     r0, #2
        beq     bd_no_disc
        cmp     r0, #0
        bne     bd_bad_comp

bd_enter_loader:
        ldr     r0, [r11, #XBUS_POLL]
        tst     r0, #POLL_MEDIA
        bne     bd_no_disc
        mov     r0, #0
        str     r0, [r0, #VEC_DABORT]
        str     r0, [r0, #LOW_ABORT_SP]
        str     r0, [r0, #LOW_ABORT_FN]
        ldr     r0, bd_boot_data_lit
        ldr     r1, [sp, #BD_PERM]
        str     r1, [r0, #8]            @ publish device permissions (spec 5.3)
        mov     r0, r8                  @ component 0x07
        ldr     r1, [sp, #BD_OS_SIZE]
        mov     r2, r10                 @ component 0x10 or 0
        ldr     r3, [sp, #BD_H10_SIZE]
        mov     r4, r8                  @ lowest scratch address
        bl      load_system
        cmp     r0, #2
        beq     bd_no_disc
        mov     r0, #BOOT_LOAD_FAILED
        b       bd_return

@ Temporary data-abort recovery: return to Svc32|I|F, clear MADAM abort bits,
@ restore boot_disc's stack pointer, and exit cleanly with BOOT_NO_DISC.
bd_abort_handler:
        adr     lr, bd_abort_svc
        movs    pc, lr
bd_abort_svc:
        ldr     r0, bd_madam_lit
        mov     r1, #0
        str     r1, [r0, #MADAM_ABORT]
        ldr     sp, [r1, #LOW_ABORT_SP]

bd_no_disc:
        mov     r0, #BOOT_NO_DISC
        b       bd_return
bd_missing_comp:
        mov     r0, #BOOT_MISSING_COMP
        b       bd_return
bd_bad_comp:
        mov     r0, #BOOT_BAD_COMP
bd_return:
        mov     r2, #0
        str     r2, [r2, #VEC_DABORT]
        str     r2, [r2, #LOW_ABORT_SP]
        str     r2, [r2, #LOW_ABORT_FN]
        ldr     r1, bd_boot_data_lit
        str     r2, [r1, #8]
        ldr     r1, bd_digest_lit
        str     r2, [r1]
        ldr     r1, bd_label_lit
        mov     r3, #LABEL_LEN
1:      str     r2, [r1], #4
        subs    r3, r3, #4
        bne     1b
        cmp     r0, #BOOT_MISSING_COMP
        andeq   r1, r7, #1              @ bd_tbl_end: bit 0 means OS present
        add     sp, sp, #BD_FRAME
        ldmfd   sp!, {r4-r11, pc}

@ check_comp_range: R0 = block offset from table, R1 = byte size, R2 = max
@ remaining blocks from table. Returns ceil(size / 2048) in R0, or 0 if bad.
check_comp_range:
        cmp     r0, #0
        beq     1f
        cmp     r1, #TRAILER_LEN + 12
        bcc     1f
        cmp     r1, #SCRATCH_LIMIT
        bhi     1f
        add     r3, r1, #BLOCK_LEN
        sub     r3, r3, #1
        mov     r3, r3, lsr #11
        cmp     r0, r2
        bhi     1f
        sub     r2, r2, r0
        cmp     r3, r2
        bhi     1f
        mov     r0, r3
        mov     pc, lr
1:      mov     r0, #0
        mov     pc, lr

@ msf_to_frame: R0 = M, R1 = S, R2 = F. Returns R0 = (60*M + S)*75 + F and
@ R3 = 0, or R3 = 1 when any field is out of Red Book range.
msf_to_frame:
        cmp     r0, #100
        bcs     1f
        cmp     r1, #60
        bcs     1f
        cmp     r2, #75
        bcs     1f
        mov     r3, r0, lsl #6
        sub     r3, r3, r0, lsl #2      @ M * 60
        add     r3, r3, r1              @ M * 60 + S
        mov     r0, r3, lsl #6
        add     r0, r0, r3, lsl #3
        add     r0, r0, r3, lsl #1
        add     r0, r0, r3              @ (M * 60 + S) * 75
        add     r0, r0, r2
        mov     r3, #0
        mov     pc, lr
1:      mov     r3, #1
        mov     pc, lr

@ mei_cmd: R0 = 7-byte command, R1 = 32-byte reply buffer, R2 = expected
@ reply length, R11 = CLIO. Returns R0 = 0 and R1 = final status byte on
@ success, R0 = 1 on command/framing error, or R0 = 2 on media change
@ (POLL_MEDIA) or poll timeout. Keeps R4-R11.
mei_cmd:
        stmfd   sp!, {r4-r7, lr}
        mov     r7, #32
1:      ldr     r3, [r11, #XBUS_POLL]
        tst     r3, #POLL_MEDIA
        bne     6f
        tst     r3, #POLL_STAT_VALID
        beq     8f
        ldr     r3, [r11, #XBUS_CMD]
        subs    r7, r7, #1
        bne     1b
        b       6f
8:      mov     r4, #0
2:      ldrb    r3, [r0, r4]
        str     r3, [r11, #XBUS_CMD]
        add     r4, r4, #1
        cmp     r4, #7
        bne     2b
        mov     r7, #POLL_TIMEOUT
3:      ldr     r3, [r11, #XBUS_POLL]
        tst     r3, #POLL_MEDIA
        bne     6f
        tst     r3, #POLL_STAT_VALID
        bne     7f
        subs    r7, r7, #1
        bne     3b
        b       6f
7:      mov     r4, #0
4:      ldr     r3, [r11, #XBUS_CMD]
        cmp     r4, #32
        bcs     5f
        strb    r3, [r1, r4]
        add     r4, r4, #1
        ldr     r5, [r11, #XBUS_POLL]
        tst     r5, #POLL_MEDIA
        bne     6f
        tst     r5, #POLL_STAT_VALID
        bne     4b
        cmp     r4, r2
        bne     5f
        ldrb    r5, [r0]
        ldrb    r6, [r1]
        cmp     r5, r6
        bne     5f
        tst     r3, #MEI_ERROR
        bne     5f
        tst     r3, #MEI_READY
        beq     5f
        mov     r0, #0
        mov     r1, r3
        ldmfd   sp!, {r4-r7, pc}
5:      mov     r0, #1
        mov     r1, r3
        ldmfd   sp!, {r4-r7, pc}
6:      mov     r0, #2
        mov     r1, #0
        ldmfd   sp!, {r4-r7, pc}

@ read_blocks: R0 = start absolute frame, R1 = block count (>= 1), R2 = DRAM
@ destination, R11 = CLIO. Reads 2048-byte sectors via XBUS PIO and verifies
@ the completion status. Returns R0 = 0 on success, 1 on read error, or 2 on
@ media change (POLL_MEDIA) or poll timeout. Keeps R4-R11.
read_blocks:
        stmfd   sp!, {r4-r7, lr}
        cmp     r1, #0
        beq     rb_err
        ldr     r3, bd_max_frames_lit
        cmp     r0, r3
        bcs     rb_err
        mov     r7, #32
1:      ldr     r3, [r11, #XBUS_POLL]
        tst     r3, #POLL_MEDIA
        bne     rb_media
        tst     r3, #POLL_STAT_VALID
        beq     8f
        ldr     r3, [r11, #XBUS_CMD]
        subs    r7, r7, #1
        bne     1b
        b       rb_media
8:      mov     r4, #0                  @ M
        ldr     r7, bd_fpm_lit          @ 4500 frames/min
2:      cmp     r0, r7
        subcs   r0, r0, r7
        addcs   r4, r4, #1
        bcs     2b
        mov     r5, #0                  @ S
3:      cmp     r0, #75
        subcs   r0, r0, #75
        addcs   r5, r5, #1
        bcs     3b
        mov     r6, r0                  @ F
        mov     r3, #0x10
        str     r3, [r11, #XBUS_CMD]
        str     r4, [r11, #XBUS_CMD]
        str     r5, [r11, #XBUS_CMD]
        str     r6, [r11, #XBUS_CMD]
        mov     r3, r1, lsr #16
        and     r3, r3, #0xFF
        str     r3, [r11, #XBUS_CMD]
        mov     r3, r1, lsr #8
        and     r3, r3, #0xFF
        str     r3, [r11, #XBUS_CMD]
        and     r3, r1, #0xFF
        str     r3, [r11, #XBUS_CMD]
        mov     r4, r1, lsl #11
        mov     r7, #POLL_TIMEOUT
4:      ldr     r3, [r11, #XBUS_POLL]
        tst     r3, #POLL_MEDIA
        bne     rb_media
        tst     r3, #POLL_DATA_VALID
        beq     5f
        ldr     r3, [r11, #XBUS_DATA]
        strb    r3, [r2], #1
        mov     r7, #POLL_TIMEOUT
        subs    r4, r4, #1
        bne     4b
        b       6f
5:      tst     r3, #POLL_STAT_VALID
        bne     rb_drain_err
        subs    r7, r7, #1
        bne     4b
        b       rb_media
6:      mov     r7, #POLL_TIMEOUT
11:     ldr     r3, [r11, #XBUS_POLL]
        tst     r3, #POLL_MEDIA
        bne     rb_media
        tst     r3, #POLL_STAT_VALID
        bne     9f
        subs    r7, r7, #1
        bne     11b
        b       rb_media
9:      mov     r4, #0
        mov     r5, #0
7:      ldr     r6, [r11, #XBUS_CMD]
        cmp     r4, #0
        moveq   r5, r6
        add     r4, r4, #1
        cmp     r4, #32
        bcs     rb_err
        ldr     r3, [r11, #XBUS_POLL]
        tst     r3, #POLL_MEDIA
        bne     rb_media
        tst     r3, #POLL_STAT_VALID
        bne     7b
        cmp     r4, #2
        bne     rb_err
        cmp     r5, #0x10
        bne     rb_err
        tst     r6, #MEI_ERROR
        bne     rb_err
        tst     r6, #MEI_READY
        beq     rb_err
        mov     r0, #0
        ldmfd   sp!, {r4-r7, pc}
rb_drain_err:
        mov     r7, #32
10:     ldr     r3, [r11, #XBUS_CMD]
        subs    r7, r7, #1
        beq     rb_err
        ldr     r3, [r11, #XBUS_POLL]
        tst     r3, #POLL_MEDIA
        bne     rb_media
        tst     r3, #POLL_STAT_VALID
        bne     10b
rb_err:
        mov     r0, #1
        ldmfd   sp!, {r4-r7, pc}
rb_media:
        mov     r0, #2
        ldmfd   sp!, {r4-r7, pc}

bd_clio_lit:
        .word   CLIO
bd_madam_lit:
        .word   MADAM
bd_abort_fn_lit:
        .word   bd_abort_handler
bd_abort_vec_lit:
        .word   0xE59FF00C              @ ldr pc, [pc, #0x0C] at 0x10 -> [0x24]
bd_sector_buf_lit:
        RESWORD res_sector
bd_label_lit:
        RESWORD res_label
bd_digest_lit:
        RESWORD res_digest
bd_boot_data_lit:
        RESWORD res_boot_data
bd_max_frames_lit:
        .word   MAX_FRAMES
bd_fpm_lit:
        .word   4500

@ ---------------------------------------------------------------------------
@ Warm DIPIR (spec 7). The ROM's own cold SOFTRES calls also pass through
@ slot 0, before LOW_KERNEL is published. They must resume on the live
@ boot_disc stack without touching it, the abort vector or the video gates.
@ ---------------------------------------------------------------------------
warm_dipir:
        mov     r0, #0
        ldr     r1, [r0, #LOW_KERNEL]
        cmp     r1, #0
        moveq   r0, #1
        moveqs  pc, lr

@ Leave SPSR_svc and SP_abt untouched. Save SP_svc, the working registers
@ and the reset link on the resident stack. Only the vector itself needs
@ to be borrowed from the kernel: its literal is in the resident block.
        mov     r1, sp
        ldr     sp, warm_stack_lit
        stmfd   sp!, {r1-r12, lr}
        ldr     r2, [r0, #VEC_DABORT]
        stmfd   sp!, {r2}
        mov     r12, sp                 @ unwind even from inside an XBUS poll
        sub     sp, sp, #BD_FRAME
        ldr     r1, warm_vector
        str     r1, [r0, #VEC_DABORT]
        ldr     r11, bd_clio_lit
        ldr     r4, [r11, #DIPIR1]
        ldr     r5, [r11, #DIPIR2]
        orrs    r1, r4, r5
        moveq   r0, #1                  @ video expansion request (spec 7.4.1)
        beq     warm_return

        ldr     r1, [r0, #LOW_KERNEL]
        ldrb    r8, [r1, #KERNEL_FLAGS]
        tst     r8, #LAUNCHED
        beq     warm_settle
        tst     r8, #RUN_NO_DISC | ACCEPT_DATA
        beq     hard_reset
warm_settle:
        mov     r0, #19                 @ one partial, then 18 full NTSC fields
        bl      wait_fields

@ Only unit 0 is populated on this target. The low nibble selects the unit
@ (drive note 1), including the alternate timing alias. Either Green latch may
@ name it. Never send a drive command for an absent unit or a live DPR.
        mov     r0, r4
        bl      old_drive
        beq     warm_probe
        mov     r0, r5
        bl      old_drive
        movne   r0, #0                  @ no supported device to inspect
        bne     warm_return
warm_probe:
        str     r0, [r11, #XBUS_SEL]
        orr     r8, r8, #0x100          @ warm, retaining the application flags
        bl      read_metadata
        cmp     r1, #0
        bne     warm_retry
        ldr     r1, [r11, #XBUS_POLL]
        tst     r1, #POLL_MEDIA         @ another change during validation
        bne     warm_retry
        cmp     r0, #BOOT_NO_DISC
        moveq   r0, #3
        beq     warm_return
        tst     r8, #LAUNCHED
        bne     warm_launched
        cmp     r0, #0
        bne     warm_restart
        tst     r7, #1
        beq     warm_restart
        tst     r7, #6
        beq     warm_restart
        ldr     r1, bd_digest_lit
        ldr     r1, [r1]
        cmp     r9, r1
        bne     hard_reset
        mov     r0, #1
        b       warm_return

warm_launched:
        cmp     r0, #0
        bne     hard_reset
        ldrb    r0, [r6, #7]
        tst     r0, #DATA_FLAGS
        beq     hard_reset
        mov     r0, #2
        b       warm_return

warm_restart:
        mov     pc, #LOW_ROM_RESTART    @ no disc system: ROM refusal path

@ Return Z for an old unit-0 latch, R0 = device address (CLIO note 15).
old_drive:
        and     r1, r0, #0xC000
        cmp     r1, #OLD_DPR
        and     r0, r0, #0xFF
        tsteq   r0, #0x0F
        mov     pc, lr

@ A CLIOT during a PIO command enters Abort mode. No abort stack access:
@ restore SVC via SPSR_abt before discarding the reader's nested frames.
warm_abort:
        adr     lr, warm_fault
        movs    pc, lr
warm_fault:
        ldr     r0, bd_madam_lit
        mov     r1, #0
        str     r1, [r0, #MADAM_ABORT]
warm_retry:
        ldr     r4, [r11, #XBUS_POLL]
        and     r4, r4, #7              @ retain interrupt enables
        orr     r0, r4, #POLL_RESET
        str     r0, [r11, #XBUS_POLL]
        mov     r0, #7                  @ hold for at least 100 ms
        bl      wait_fields
        str     r4, [r11, #XBUS_POLL]
        mov     r0, #37                 @ settle for at least 600 ms
        bl      wait_fields
        orr     r0, r4, #POLL_MEDIA     @ release latched MDAFF (drive note 2)
        str     r0, [r11, #XBUS_POLL]   @ arm the caller's next SOFTRES
        mov     r0, #0
warm_return:
        mov     sp, r12
        ldmfd   sp!, {r2}
        mov     r1, #0
        str     r2, [r1, #VEC_DABORT]
        ldr     r1, bd_madam_lit
        ldr     r2, [r1, #MCTL]
        orr     r2, r2, #VIDEO_GATES
        str     r2, [r1, #MCTL]
        ldmfd   sp!, {r1-r12, lr}
        mov     sp, r1
        movs    pc, lr

@ Count F0 transitions, independent of the kernel's SLACK and timers
@ (CLIO note 11). DMA gates are off, but VCNT keeps advancing.
wait_fields:
        ldr     r1, [r11, #VCNT]
1:      ldr     r2, [r11, #VCNT]
        eor     r3, r1, r2
        tst     r3, #0x800
        beq     1b
        mov     r1, r2
        subs    r0, r0, #1
        bne     1b
        mov     pc, lr

@ Spec 7.5, CLIO notes 12, 17 and 18. Drive audio enable low, arm the
@ watchdog once and hold XBUS in reset until ROD releases it. Do not jump
@ to cold code: the board itself must reset the chips and ROM overlay.
hard_reset:
        mov     r0, #0x20
        str     r0, [r11, #ADBIO]
        mov     r0, #0x0B
        str     r0, [r11, #WDOG]
        mov     r0, #EXP_RESET
        str     r0, [r11, #SET_EXP_CTL]
        b       .

warm_stack_lit:
        RESWORD res_end
warm_vector:
        .word   0xE59FF000 + (RES_BASE + (res_abort_fn - res_start) - VEC_DABORT - 8)

@ ---------------------------------------------------------------------------
@ Cold refusal screen (spec 3.4 and 8.3). Only boot_disc supplies the index.
@ Neither the strings nor the glyphs come from the disc. Leave R0 and the
@ resident stack intact for diagnosis. There is no running kernel to retry.
@ ---------------------------------------------------------------------------
show_status:
        cmp     r0, #BOOT_MISSING_COMP
        cmpeq   r1, #1
        moveq   r1, #0                  @ extra line for the missing helper
        movne   r1, r0                  @ otherwise index by BOOT_* directly
        adr     r2, status_lines
        ldr     r11, [r2, r1, lsl #2]
        adr     r1, title
        bl      draw_line
        mov     r1, r11
        bl      draw_line
        adr     r1, retry
        bl      draw_line

@ The list and all three lines are complete. Preserve the other MCTL bits.
        ldr     r1, bd_madam_lit
        ldr     r2, [r1, #MCTL]
        orr     r2, r2, #VIDEO_GATES
        str     r2, [r1, #MCTL]
park:
        b       park

status_lines:
        .word   missing_helper
        .word   insert_disc, wrong_disc, bad_label, bad_table
        .word   missing_os, bad_component, load_failed

@ Centre each line at assembly time. A glyph occupies five cells plus one
@ space, except for the last glyph. Each cell covers 2x2 or 4x4 pixels.
        .macro  caption name, y, scale, ink, text
\name:
        .word   FRAME + 4 * (320 * (\y / 2) + 160 - (6 * (2f - 1f) - 1) * \scale / 2)
        .word   (\ink << 16) | \ink, 4 * \scale
1:      .ascii  "\text"
2:      .byte   0
        .if     (6 * (2b - 1b) - 1) * \scale > 320
        .error  "caption wider than the message buffer"
        .endif
        .balign 4
        .endm

        caption title,           52, 4, 0x1F9F, "TOPEMU"
        caption retry,          164, 2, 0x5298, "RESET TO TRY AGAIN"
        caption insert_disc,    114, 2, 0x7FFF, "INSERT A 3DO DISC"
        caption wrong_disc,     114, 2, 0x7FFF, "NOT A 3DO DISC"
        caption bad_label,      114, 2, 0x7FFF, "VOLUME LABEL ERROR"
        caption bad_table,      114, 2, 0x7FFF, "BOOT TABLE ERROR"
        caption missing_os,     114, 2, 0x7FFF, "MISSING DISC OS"
        caption missing_helper, 114, 2, 0x7FFF, "MISSING HELPER CODE"
        caption bad_component,  114, 2, 0x7FFF, "COMPONENT ERROR"
        caption load_failed,    114, 2, 0x7FFF, "SYSTEM LOAD FAILED"

@ R1 points at a caption. MADAM note 1: a word holds the even and odd
@ pixels of one column. Write the same RGB555 value to both halves. Clear
@ bits are already black from setup_display. Clobbers R1-R10 and R12.
        .equ    ROW_PAIR, 320 * 4
draw_line:
        ldmia   r1!, {r2-r4}            @ origin, paired ink, cell width in bytes
next_letter:
        ldrb    r5, [r1], #1
        cmp     r5, #0
        moveq   pc, lr
        cmp     r5, #' '
        beq     advance_letter
        cmp     r5, #'3'
        moveq   r5, #0
        subne   r5, r5, #64             @ A..Z map to 1..26
        adr     r6, glyphs
        add     r6, r6, r5, lsl #3
        mov     r7, r2
        mov     r8, #7
glyph_row:
        ldrb    r9, [r6], #1
        mov     r10, #16                @ leftmost bit
        mov     r12, r7
glyph_column:
        tst     r9, r10
        beq     next_column
        str     r3, [r12]
        str     r3, [r12, #4]
        cmp     r4, #16                 @ larger title cells span two row pairs
        streq   r3, [r12, #8]
        streq   r3, [r12, #12]
        streq   r3, [r12, #ROW_PAIR]
        streq   r3, [r12, #ROW_PAIR + 4]
        streq   r3, [r12, #ROW_PAIR + 8]
        streq   r3, [r12, #ROW_PAIR + 12]
next_column:
        add     r12, r12, r4
        movs    r10, r10, lsr #1
        bne     glyph_column
        add     r7, r7, #ROW_PAIR
        cmp     r4, #16
        addeq   r7, r7, #ROW_PAIR
        subs    r8, r8, #1
        bne     glyph_row
advance_letter:
        add     r2, r2, r4, lsl #2
        add     r2, r2, r4, lsl #1
        b       next_letter

@ Original 5x7 lettering. Seven row masks from top to bottom and one pad.
glyphs:
        .byte   30,  1,  1, 14,  1,  1, 30, 0   @ 3
        .byte   14, 17, 17, 31, 17, 17, 17, 0   @ A
        .byte   30, 17, 17, 30, 17, 17, 30, 0   @ B
        .byte   15, 16, 16, 16, 16, 16, 15, 0   @ C
        .byte   28, 18, 17, 17, 17, 18, 28, 0   @ D
        .byte   31, 16, 16, 30, 16, 16, 31, 0   @ E
        .byte   31, 16, 16, 30, 16, 16, 16, 0   @ F
        .byte   15, 16, 16, 23, 17, 17, 15, 0   @ G
        .byte   17, 17, 17, 31, 17, 17, 17, 0   @ H
        .byte   31,  4,  4,  4,  4,  4, 31, 0   @ I
        .byte    7,  2,  2,  2,  2, 18, 12, 0   @ J
        .byte   17, 18, 20, 24, 20, 18, 17, 0   @ K
        .byte   16, 16, 16, 16, 16, 16, 31, 0   @ L
        .byte   17, 27, 21, 21, 17, 17, 17, 0   @ M
        .byte   17, 25, 25, 21, 19, 19, 17, 0   @ N
        .byte   14, 17, 17, 17, 17, 17, 14, 0   @ O
        .byte   30, 17, 17, 30, 16, 16, 16, 0   @ P
        .byte   14, 17, 17, 17, 21, 18, 13, 0   @ Q
        .byte   30, 17, 17, 30, 20, 18, 17, 0   @ R
        .byte   15, 16, 16, 14,  1,  1, 30, 0   @ S
        .byte   31,  4,  4,  4,  4,  4,  4, 0   @ T
        .byte   17, 17, 17, 17, 17, 17, 14, 0   @ U
        .byte   17, 17, 17, 17, 17, 10,  4, 0   @ V
        .byte   17, 17, 17, 21, 21, 27, 17, 0   @ W
        .byte   17, 17, 10,  4, 10, 17, 17, 0   @ X
        .byte   17, 17, 10,  4,  4,  4,  4, 0   @ Y
        .byte   31,  1,  2,  4,  8, 16, 31, 0   @ Z
