; Start-up stub: reset the CPU state and call the C entry point. Own source.
        .import _kernel
        .segment "STARTUP"
reset:  sei
        cld
        ldx #$ff
        txs
        jmp _kernel
        .segment "VECTORS"
        .word reset, reset
