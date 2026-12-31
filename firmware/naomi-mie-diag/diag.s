; SPDX-License-Identifier: MPL-2.0
; Diagnostic program for the Z80 of the Sega 315-6146 MIE. README.md has the
; commands. It is written from the register description in
; crates/top-arcade-naomi/src/mie.rs and shares nothing with Sega's program.

        .equ    TXB,      0x01          ; 7000: start a reply
        .equ    CTXB,     0x02          ; 7000: continue a reply
        .equ    ENDP,     0x04          ; 7000: this part is the last one
        .equ    EMP,      0             ; 7001: the buffer is empty
        .equ    RFB,      5             ; 7001: a request arrived
        .equ    CONTROL,  0x7000
        .equ    LENGTH,   0x7003        ; words left, minus one
        .equ    BUFFER,   0x7004        ; eight words

        .equ    EEPROM,   0x03          ; out: 4 = DI, 5 = CS, 6 = SK
        .equ    PANEL,    0x05          ; in: 7 = DO
        .equ    PORT_DIR, 0x08
        .equ    ADC,      0x0F
        .equ    SERIAL,   0x10
        .equ    LINE,     0x15          ; 0 = readable, 6 = sent
        .equ    IRQ_ON,   0x30
        .equ    IRQ_SEL,  0x50
        .equ    DRIVER,   0x90
        .equ    SENSE,    0x91

        .equ    REQUEST,  0x7900        ; 32 bytes
        .equ    REPLY,    0x7A00        ; 64 bytes
        .equ    STACK,    0x8000
        .equ    FETCHED,  59            ; longest JVS answer that fits a reply

        .org    0x0000
start:  ld      sp,STACK
        xor     a
        ld      i,a                     ; vectors in page 0
        im      2
        out     (EEPROM),a              ; deselected before the pins are driven
        ld      a,0xF7                  ; port 3 is the only output
        out     (PORT_DIR),a
        xor     a
        out     (IRQ_SEL),a             ; the Maple engine uses level 0
        inc     a
        out     (IRQ_ON),a
        ei
idle:   halt                            ; everything happens in the interrupt,
        jr      idle                    ; so it has no registers to save

; Clock the top B bits of DE into the EEPROM. The first one also selects it.
shift:  sla     e
        rl      d
        ld      a,1
        rla                             ; 1 then the bit: CS and DI
        rlca
        rlca
        rlca
        rlca
        out     (EEPROM),a
        set     6,a
        out     (EEPROM),a
        djnz    shift
        ret

; Send a ten-bit EEPROM command: A = start bit and opcode in bits 7-5, and the
; address at REQUEST+4.
select: ld      c,a
        ld      a,(REQUEST+4)
        and     0x7F
        ld      d,a
        ld      e,0
        srl     d
        rr      e
        srl     d
        rr      e
        ld      a,d
        or      c
        ld      d,a
        ld      b,10
        jr      shift

        .org    0x00F2
        .word   maple                   ; interrupt level 0

maple:  ld      a,(CONTROL+1)
        bit     RFB,a
        jp      z,done                  ; a reset pattern has no answer
        ld      hl,BUFFER
        ld      de,REQUEST
        ld      bc,32
        ldir
        ld      hl,REPLY
        ld      de,REPLY+1
        ld      bc,63
        ld      (hl),0
        ldir
        ld      a,(REQUEST+2)           ; answer the sender
        ld      (REPLY+1),a
        ld      a,(REQUEST+1)
        ld      (REPLY+2),a

        ld      hl,send
        push    hl                      ; every command returns to the reply
        ld      a,(REQUEST)
        sub     0xD0
        jp      z,panel
        dec     a
        jp      z,eeread
        dec     a
        jp      z,eewrit
        dec     a
        jp      z,jvsput
        dec     a
        jp      z,jvsget
        ld      a,0xFD                  ; unknown command
        ld      (REPLY),a
        ret

send:   ld      a,(REPLY+3)
        ld      (LENGTH),a              ; payload words = all words minus one
        inc     a
        ld      b,a                     ; words left
        ld      c,TXB
        ld      hl,REPLY
part:   push    bc
        ld      de,BUFFER
        ld      bc,32
        ldir
        pop     bc
        ld      a,b
        cp      9
        jr      c,last
        sub     8
        ld      b,a
        ld      a,c
        ld      (CONTROL),a
sent:   ld      a,(CONTROL)
        rra
        jr      nc,done                 ; the host gave this reply up
        ld      a,(CONTROL+1)
        bit     EMP,a
        jr      z,sent
        ld      c,TXB+CTXB
        jr      part
last:   ld      a,c
        or      ENDP
        ld      (CONTROL),a
done:   ei
        reti

; D0: panel port, cable sense, analog channel 0.
panel:  call    data1
        in      a,(PANEL)
        ld      (REPLY+4),a
        in      a,(SENSE)
        ld      (REPLY+5),a
        xor     a
        out     (ADC),a
        in      a,(ADC)
        ld      (REPLY+6),a
        ret

; Data reply with one word.
data1:  ld      hl,0x0108
        jr      header
; Acknowledge without data.
ack:    ld      hl,0x0007
header: ld      a,l
        ld      (REPLY),a
        ld      a,h
        ld      (REPLY+3),a
        ret

; D1: read the EEPROM byte at the address in the request.
eeread: call    data1
        ld      a,0xC0
        call    select
        ld      b,8
bit_in: ld      a,0x20
        out     (EEPROM),a
        ld      a,0x60
        out     (EEPROM),a
        in      a,(PANEL)
        rla
        rl      c
        djnz    bit_in
        ld      a,c
        ld      (REPLY+4),a
        jr      desel

; D2: write the second byte of the request to the address in the first one.
eewrit: ld      de,0x9800               ; write enable
        ld      b,10
        call    shift
        call    desel
        ld      a,0xA0
        call    select
        ld      a,(REQUEST+5)
        ld      d,a
        ld      b,8
        call    shift
        call    ack
desel:  xor     a
        out     (EEPROM),a
        ret

; D3: put a JVS packet on the serial line: a length, then the bytes.
jvsput: call    ack
        ld      hl,REQUEST+4
        ld      b,(hl)
        inc     hl
        ld      a,b
        or      a
        ret     z
        ld      c,SERIAL
        ld      a,1
        out     (DRIVER),a
        otir
drain:  in      a,(LINE)
        bit     6,a
        jr      z,drain
        xor     a
        out     (DRIVER),a
        ret

; D4: take what the JVS line has received: a length, then the bytes.
jvsget: ld      hl,0x0F08
        call    header
        ld      hl,REPLY+5
        ld      bc,FETCHED*256
take:   in      a,(LINE)
        rra
        jr      nc,taken
        in      a,(SERIAL)
        ld      (hl),a
        inc     hl
        inc     c
        djnz    take
taken:  ld      a,c
        ld      (REPLY+4),a
        ret
