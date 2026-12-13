    org $0100
    public entry
entry:
    ld a, 3
again:
    dec a
    jr nz, again
    ret
    defc amount = 3
