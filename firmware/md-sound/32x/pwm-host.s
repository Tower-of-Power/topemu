| SPDX-License-Identifier: 0BSD
| TopSound 32X host-side synchronisation. Call after the master starts the player.
        .text
        .global topsound_pwm_ready,topsound_pwm_start
topsound_pwm_ready:
        btst    #0,0xa15121
        beq.s   topsound_pwm_ready
        rts
topsound_pwm_start:
        move.b  #1,0xa15120
        rts
