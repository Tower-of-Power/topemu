/* SPDX-License-Identifier: MPL-2.0
 * Single-source F, crates/top-core/src/x32/pro.rs and pro/music.rs.
 * PASS at $ff0100 after a bank switch and the MD+ play/stop protocol.
 */
        .text
        .org 0
        .long 0x00fffff0, start
        .org 0x100
        .ascii "SEGA SSF        "
        .org 0x120
        .ascii "TOWER OF POWER PRO TEST"
        .org 0x190
        .ascii "J"
        .org 0x1a4
        .long 0x00400001
        .org 0x1f0
        .ascii "U"
        .org 0x200
start:
        move.w  #0x0008, 0x00a130f2
        cmpi.w  #0xbeef, 0x00080000
        bne.s   fail
        move.w  #0x1103, 0x0003f7fe
        move.w  #0xcd54, 0x0003f7fa
        cmpi.w  #0x5241, 0x0003f7f6
        bne.s   fail
        tst.w   0x0003f7fe
        bne.s   fail
        move.w  #0x1102, 0x0003f7fe
        move.w  #0x1300, 0x0003f7fe
        move.w  #0x1103, 0x0003f7fe
        tst.w   0x0003f7fe
        beq.s   fail
busy:
        tst.w   0x0003f7fe
        bne.s   busy
        move.w  #0x1234, 0x0003f7fa
        move.l  #0x50415353, 0x00ff0100
done:
        bra.s   done
fail:
        move.l  #0x4641494c, 0x00ff0100
        bra.s   done
        .org 0x400000
        .word 0xbeef
