# Atari XEGS oracle scope

The Atari XEGS uses the Altirra Hardware Reference Manual for board behavior,
including ROM banking, the detachable keyboard and cartridge signals. The
headless captures for the previous computer scope booted from disks on
different boards. A qualified XEGS cartridge capture is pending.

The MAME `xegs` driver requires the combined game, BASIC and OS ROM listed in
[A8.md](A8.md). Earlier oracle work did not have that image. Record the OS,
built-in firmware and cartridge identities by hash when qualifying a capture.

## References

- [Altirra 4.40 and Altirra Hardware Reference Manual](https://virtualdub.org/altirra.html),
  manual SHA-256 `1909927618a7f4a6771d2dc7ef1785ba9b13453edba57122165f57c1504d1c89`.
- [MAME at revision 83e7f7b5](https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726),
  `src/mame/atari/atari400.cpp:2388–2476,2500–2515` (XEGS board).
