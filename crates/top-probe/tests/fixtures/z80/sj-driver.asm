    DEFDEVICE MDZ80, $2000, 8
    DEVICE MDZ80
    ORG $0100
start:
    ld a, 3
    INCLUDE "sj-helper.inc"
    jr start

    ORG $8100
banked:
    ret
