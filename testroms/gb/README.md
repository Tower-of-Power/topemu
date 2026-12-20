# Game Boy test-only boot stub

Minimal project-authored 256-byte RGBDS boot stub (`boot_stub.asm`) for
exercising the `$0000–$00FF` boot overlay and `$FF50` write-once handover path
on both DMG (`BOOT_A = $01`) and MGB (`BOOT_A = $FF`) without shipping any
vendor ROM bytes or Nintendo logo data.

This fixture is strictly for `#782` CORE1 unit tests; the full open boot ROMs
for DMG/MGB and CGB/AGB live in `firmware/gb-boot/` under `#793` and `#804`.

## Building

```sh
make -C testroms/gb OUT=/tmp/gb-boot-stub
```

The outputs are exact 256-byte binaries (`boot_stub_dmg.bin` and
`boot_stub_mgb.bin`) whose final two bytes at `$00FE–$00FF` are `ldh [$50], a`
(`$E0 $50`), unmapping the boot overlay so the next opcode fetch runs at
cartridge `$0100`.
