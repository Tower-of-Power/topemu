| SPDX-License-Identifier: 0BSD
| Bare MD fixture. Only level 6 is unmasked in the load variant.
        .text
        .long 0xfffff0,boot
        .rept 28
        .long fault
        .endr
        .long vblank
        .rept 33
        .long fault
        .endr
        .ascii "SEGA MEGA DRIVE "
        .ascii "(C)TOP  2026.DEC"
        .ascii "TOPSOUND"
        .org 0x150,0x20
        .ascii "TOPSOUND"
        .org 0x180,0x20
        .ascii "GM 00000014-02"
        .word 0                  | checksum filled after stream placement
        .ascii "J"
        .org 0x1a0,0x20
        .long 0,0x1ffff,0xff0000,0xffffff
        .org 0x1f0,0x20
        .ascii "JUE"
        .org 0x200,0x20
boot:
        move.w  #0x2700,%sr
        move.b  0xa10001,%d0
        andi.b  #15,%d0
        beq.s   unlocked
        move.l  #0x53454741,0xa14000
unlocked:
        lea     0xc00004,%a2
        move.w  #0x8134,(%a2)    | H32 forced blank, VINT, DMA, MD
        move.w  #0x8f02,(%a2)
        lea     0xa11100,%a3
        move.w  #0x100,(%a3)
        move.w  #0x100,0xa11200
grant:
        btst    #0,(%a3)
        bne.s   grant
        lea     player,%a0
        lea     0xa00000,%a1
        move.w  #player_end-player-1,%d0
copy:
        move.b  (%a0)+,(%a1)+
        dbra    %d0,copy
        move.w  #0,(%a3)
        .if LOAD
        moveq   #0,%d1
sleep:
        stop    #0x2500
        bra.s   sleep
        .endif
fault:
        stop    #0x2700
        bra.s   fault

vblank:
        | Sweep the launch phase by five DBRA iterations per field.
        move.w  %d1,%d0
delay:
        dbra    %d0,delay
        addq.w  #5,%d1
        | One short external ROM-to-VRAM DMA followed by a bus grant.
        move.w  #0x9308,(%a2)
        move.w  #0x9400,(%a2)
        move.w  #0x9500,(%a2)
        move.w  #0x9600,(%a2)
        move.w  #0x9700,(%a2)
        move.l  #0x40000080,(%a2)
        move.w  #0x100,(%a3)
ack:
        btst    #0,(%a3)
        bne.s   ack
        nop
        move.w  #0,(%a3)
        rte
player:
        .incbin "player.bin"
player_end:
