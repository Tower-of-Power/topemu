# Atari 5200 test boot monitor

The project-authored reset stub is for explicit synthetic test boots.
Production firmware lookup must exclude it. It is not a stock monitor
replacement and provides no monitor calls or controller or video setup.

Map the 2 KiB image at `$F800–$FFFF` and start SALLY through its normal
reset vector. The stub masks IRQ, clears decimal, initializes the stack,
clears the fixture mailbox at `$0080` and jumps through the cartridge boot
vector at `$BFFE`. The stub traps unexpected NMI and IRQ entry.

See the [build instructions and paired cartridge](../../testroms/a5200/README.md).
