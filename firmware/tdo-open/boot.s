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

        .equ    TRAILER_LEN,     64             @ spec 4.1: signature trailer
        .equ    AIF_RELOC,       0x04           @ spec 4.2
        .equ    AIF_RO,          0x14
        .equ    AIF_RW,          0x18
        .equ    AIF_ZI,          0x20
        .equ    AIF_STACK,       0xA8
        .equ    MEM_LIMIT,       0x100000       @ spec 4.7: below 1 MiB
        .equ    PAGE_SHIFT,      15             @ spec 4.3: 2 MiB / 64
        .equ    KERNEL_STACKS,   0x2800         @ spec 5.1: reserve 10 KiB

@ One entry of the loader's file table, in placement order: helper code,
@ kernel, operator, filesystem.
        .equ    F_SRC,           0              @ stored image, 0: no such file
        .equ    F_SIZE,          4              @ stored size in bytes
        .equ    F_ADDR,          8              @ address stored in front of it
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
@ Owed: the name check of a relocatable system, and error codes per check.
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

@ The kernel's relocation word selects the placement of all files (spec 4.3).
        ldr     r1, [r0, #AIF_RELOC]
        ldr     r2, nop_word_lit
        cmp     r1, r2
        bne     place_relocatable

@ Fixed kernel: every file at the address stored in front of it.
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
        b       placed

@ Relocatable kernel: a cursor from the end of the resident part.
place_relocatable:
        ldr     r0, stack_top_lit
        ldr     r1, [r8, #F_SRC]
        cmp     r1, #0
        strne   r0, [r8, #F_DEST]
        ldrne   r1, [r8, #F_MEM]
        addne   r0, r0, r1
        @ Kernel: round up to 1,024 bytes, then leave room for its stacks.
        add     r0, r0, #0x400
        sub     r0, r0, #1
        mov     r0, r0, lsr #10
        mov     r0, r0, lsl #10
        ldr     r1, [r8, #KERNEL + F_SRC]
        ldr     r2, [r1, #AIF_STACK]
        cmp     r2, #MEM_LIMIT
        bcs     load_bad
        cmp     r2, #KERNEL_STACKS
        movcc   r2, #KERNEL_STACKS
        add     r0, r0, r2
        str     r0, [r8, #KERNEL + F_DEST]
        ldr     r1, [r8, #KERNEL + F_MEM]
        add     r0, r0, r1
        @ Operator: the next page.
        add     r0, r0, #1 << PAGE_SHIFT
        sub     r0, r0, #1
        mov     r0, r0, lsr #PAGE_SHIFT
        mov     r0, r0, lsl #PAGE_SHIFT
        str     r0, [r8, #OPERATOR + F_DEST]
        ldr     r1, [r8, #OPERATOR + F_MEM]
        add     r0, r0, r1
        @ Filesystem: the first page at or after the operator's end plus the
        @ operator's stack size, where the kernel starts its search.
        ldr     r1, [r8, #OPERATOR + F_SRC]
        ldr     r2, [r1, #AIF_STACK]
        cmp     r2, #MEM_LIMIT
        bcs     load_bad
        add     r0, r0, r2
        add     r0, r0, #1 << PAGE_SHIFT
        sub     r0, r0, #1
        mov     r0, r0, lsr #PAGE_SHIFT
        mov     r0, r0, lsl #PAGE_SHIFT
        str     r0, [r8, #FILESYSTEM + F_DEST]
        ldr     r1, [r8, #FILESYSTEM + F_MEM]
        add     r1, r0, r1
        str     r1, [r8, #FILESYSTEM + F_ZEND]
        @ Clear from the end of each stored file to the start of the next.
        str     r0, [r8, #OPERATOR + F_ZEND]
        ldr     r0, [r8, #OPERATOR + F_DEST]
        str     r0, [r8, #KERNEL + F_ZEND]
        ldr     r0, [r8, #KERNEL + F_DEST]
        str     r0, [r8, #F_ZEND]

@ Every file word aligned, above the resident part and below the scratch area.
placed:
        mov     r2, r8
        mov     r7, #4
5:      ldr     r0, [r2, #F_SRC]
        cmp     r0, #0
        beq     6f
        ldr     r0, [r2, #F_DEST]
        tst     r0, #3
        bne     load_bad
        ldr     r1, stack_top_lit
        cmp     r0, r1
        bcc     load_bad
        cmp     r0, r11
        bhi     load_bad
        ldr     r1, [r2, #F_MEM]
        add     r1, r0, r1
        cmp     r1, r11
        bhi     load_bad
6:      add     r2, r2, #F_LEN
        subs    r7, r7, #1
        bne     5b

@ No two files overlap.
        mov     r2, r8
        mov     r7, #3
7:      add     r3, r2, #F_LEN
        mov     r6, r7
8:      ldr     r0, [r2, #F_SRC]
        ldr     r1, [r3, #F_SRC]
        cmp     r0, #0
        cmpne   r1, #0
        beq     9f
        ldr     r0, [r2, #F_DEST]
        ldr     r1, [r3, #F_DEST]
        ldr     r4, [r3, #F_MEM]
        add     r4, r1, r4
        cmp     r0, r4
        bcs     9f
        ldr     r4, [r2, #F_MEM]
        add     r4, r0, r4
        cmp     r1, r4
        bcc     load_bad
9:      add     r3, r3, #F_LEN
        subs    r6, r6, #1
        bne     8b
        add     r2, r2, #F_LEN
        subs    r7, r7, #1
        bne     7b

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
nop_word_lit:
        .word   0xE1A00000              @ spec 4.2: runs only at its base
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
