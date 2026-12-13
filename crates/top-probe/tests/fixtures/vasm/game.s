        org     0
Vector:
        dc.l    $ffff0000,Start
        org     $200
Start:
Count   equ     3
        moveq   #Count,d0
.loop:  subq.w  #1,d0
        bne.s   .loop
        include "helper part.s"
        org     $240
Done:
        move.l  #$12345678,d1
        rts
Message:
        dc.b    "Hello from the debugger"
        even
        macro Emit
        moveq   #2,d0
        nop
        endm
        Emit
        rts
