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
        .equ    VDL_HEAD,        0x580          @ MADAM note 15
        .equ    FRAME,           0x300000 - 0x40000  @ spec 8.3
        .equ    FRAME_BYTES,     320 * 240 * 2
        .equ    VDL,             FRAME + FRAME_BYTES
        .equ    SPORT_COLOR,     0x03202000
        .equ    SPORT_FILL,      0x03204000
        .equ    FRAME_PAGE,      (FRAME - 0x200000) / 2048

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
        bl      setup_display

@ Owed (T5): drive start, label and record table, screens. They will call
@ load_system. Until then the ROM stops here with the resident part installed.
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
@ structural check of spec 4.7 fails; nothing was copied then.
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

@ Helper code: one file.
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

        ldr     r0, [r8, #KERNEL + F_DEST]
        ldr     r1, [r8, #F_SRC]
        cmp     r1, #0
        ldrne   r1, [r8, #F_DEST]
        b       enter_kernel

load_bad:
        mov     r0, #1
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
