; SPDX-License-Identifier: 0BSD
; Neo Geo Pocket sound player. Origin $0000.
; The two STREAM immediates are assembled as $EEEE and patched by the exporter.
; See README.md for the stream.

        di
        ld      sp, $1000
        ld      hl, $EEEE
frame:
        ld      a, (hl)
        inc     hl
        cp      $FF
        jr      z, stop
        cp      $FE
        jr      z, jump
        bit     7, a
        jr      z, writes
        and     $7F
        ld      b, a
idle:
        call    wait
        djnz    idle
        jr      frame
writes:
        ld      b, a
        call    wait
write:
        ld      a, (hl)
        inc     hl
        ld      c, a
        ld      a, (hl)
        inc     hl
        ld      e, a
        ld      a, c
        or      a
        jr      z, right
        dec     a
        jr      z, left
        ld      a, c
        ld      ($0FE0), a
        ld      a, e
        ld      ($0FE1), a
        ld      ($C000), a
        jr      next
right:
        ld      a, e
        ld      ($4000), a
        jr      next
left:
        ld      a, e
        ld      ($4001), a
next:
        djnz    write
        jr      frame
jump:
        ld      e, (hl)
        inc     hl
        ld      d, (hl)
        ld      hl, $EEEE
        add     hl, de
        jr      frame
stop:
        halt
        jr      stop
wait:
        ld      de, 64
burn:
        dec     de
        ld      a, d
        or      e
        jr      nz, burn
        ret
