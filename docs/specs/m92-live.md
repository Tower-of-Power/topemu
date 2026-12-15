# Mega EverDrive PRO M92 live cartridge

Research only. All behaviours below have **single-source** confidence, describing
[MicroNut99/ares_android cd32x-v1.17](https://github.com/MicroNut99/ares_android/releases/tag/cd32x-v1.17)
at 594e0053ca42d5e074287369cd6116413c15975e. W refers to
ares/md/cartridge/board/m92fx/m92fx_board.h, H to tools/m92host/m92host.h.
The researcher inspected the reference. Implement independently from this contract.
No claim of silicon accuracy. This is a live device, never replay a recording.

## Activation and ownership

W:35–43,110–119,346–368 and top-core/src/x32/pro.rs:128–150.
The V27 reference cartridge has SHA-1 40be0f7e04bb26dcaa7551f3df7e68fd7ac8b3f2.
Its sibling mega-pro.rbf has SHA-1 b97c69dda97fd905129e92978daa588e20feca56.
Only the latter identifies the hardware profile. The RBF is never executed.

TopEmu loader policy, independent of hardware timing. An explicit M92 request
takes priority over a per-image `.fpga` file. Otherwise, for 32X images with
`SEGA SSF` at $100 and a sibling RBF, use the folder's `mega-pro.rbf.ares`
model declaration or identify the RBF by digest. This folder convention is
documented in the [ares CD32X guide](https://github.com/MicroNut99/ares_android/blob/main/README-CD32X.md)
(single source). A custom project can target the built-in board 0 layout
without either reference file. The guest still has to stage data and arm
the window. The [board contract](m92-board.md) limits the supported layouts.

Use PRO mapper and optional sibling MD+ CUE. Bank 26 offsets below are bytes
after mapping. Preserve ordinary memory writes and other banks including saves.
From 41000 through 413FF each aligned long uses a shared high-word latch and
commits on the low word. Long index 0 selects board (9 bits), 1 DIP (24 bits),
2 first scanline (default 8, max 16), FF arms on 4D39324B and disarms otherwise.
At arm pass the current first B80000 bytes of PSRAM in bus order to the host.
Require successful initialization. Board byte 0 is Leo (version 0209), 6 is
Gun Force II (0219). No synthetic success on a missing host.

## Reads and scheduling

W:66–93,168–176,234–245,261–343. Advance before accesses using emulated time.
Read 40080 after arming starts once, first frame due immediately on next
advance, then every 16666 emulated microseconds in this reference (at most
four overdue frames per access, discard excess backlog). Pause/resume/reset
on reads 40180/2/4 while running. Resume makes a frame due immediately.
Reset the host and frame counters, front=3 (none), next destination=0.
Lock via 40100–4017F, low two word address bits select slot, 3 releases
(reads then see slot 2). Initially unlocked. After publication choose the
lowest of 0..2 excluding front and lock. Before arming reads fall through.
Register words from 40000–400FF mirror every 32 bytes except offset bit 5
selects effects busy. Words 0..8: published frame number, front index,
publication count, sound cursor, signature 4D39, zero, version, status
(bits 0 running, 1 armed, 2 paused), selected RAM word (even byte low).
Others zero. Counters wrap at 16 bits. Read 50000–5FFFF to select RAM word
by low 15 word address bits, base E0000. Read 4C000–4C7FF to write byte
from word address bits 7:0, bits 9:8 select odd for 2, both for 3, even
otherwise. Player 1/2 latch low 12 word address bits on 60000–67FFF /
70000–77FFF reads. Side effects alone need not override underlying data.

## Picture and audio

W:120–176,301–343. Supply pads and DIP before each frame, then increment
frame number. Drain sound until negative into 512-word ring at 4E000–4E3FF,
high byte frame modulo 256, low command byte. Cursor wraps at 512.
44000–45FFF selects low 12 PSRAM word address bits, 46000–47FFF supplies
upper 10 from word address and fetches 512 successive words. Busy reads
return 1 twice then 0. Read buffer at 48000–487FF mirrored every 512 words.

Locked buffer below 40000, **word** indices here. Crop 320x224 from 320x240
BGR555 at selected line. Palette 0..255 assigns black zero, then nonblack
colours in first appearance order. On overflow quantize entire image to
RRRGGGBB from most significant channel bits and expand by bit repetition.
100..103 hold payload word count, nonblack count (256 if fixed), frame,
flags (2 fixed, 4 packed). Line starts at 200+y relative to 200, payload
at 300. Runs cannot span lines, high byte length minus one, low index.
Above 35840 runs use packed pairs for the entire image, earlier pixel high.
Unpopulated buffer space starts at zero.

## Historical reference interface

The desktop and CLI use the [built-in M92 board](m92-board.md).
The following ABI and isolated measurements describe the original
comparison target only. The project does not load a shared library.

H:14–25, tools/m92host/README.md:3–14. C ABI, global state. m92h_init
(const uint8_t*, uint32_t length, int board) returns int zero on success.
Void calls m92h_reset(), m92h_inputs(uint16_t,uint16_t,uint32_t),
m92h_frame(), m92h_poke(uint32_t,uint8_t). m92h_peek(uint32_t) returns
uint8_t, m92h_sndcmd() int, m92h_picture() const uint16_t pointer.
No state export. Keep optional user-supplied native code outside top-core,
explicit trusted absolute path only, never discover executables alongside
media. Do not bundle the FBNeo-derived library. Prevent concurrent global
sessions and unsupported state-dependent operations. Test with synthetic
fixtures and verify separately with owner media. No game data in source.

## Host-only check on Apple silicon

On 2026-12-14 the researcher used the unmodified upstream tools/m92host
build.sh with its linux argument and Apple clang on arm64 macOS. The
upstream source pin in fetch_fbneo.sh was FBNeo
75aa6e9abf1cf4d8a4c2a4fce45fddd8c6a3c32d. The output named libm92host.so
was an arm64 Mach-O dynamic library. All files were temporary. Reproduction
from the pinned reference checkout in an isolated scratch directory:

1. Run bash tools/m92host/fetch_fbneo.sh fb, then
   bash tools/m92host/build.sh fb out linux. Verify file type with file
   and exported symbols with nm -gU. Keep the upstream license with any
   local copy. No binary is included here.
2. Load with an absolute path, initialize from the V27 cartridge above
   and board 0. Reset, write 71 hex at E1234 hex, read back and reset.
3. For 3600 calls to the frame function supply zero pads and DIP first,
   drain commands after each frame, then SHA-256 the 153600 picture bytes.
   Observed 2614 distinct digests and 3 commands. A separate 600-frame
   run with DIP FFFFFF yielded only 7 distinct digests and 1 command.
   Always pass the guest's DIP value. These counts describe isolated
   library runs, not a 32X boot, audio output or hardware validation.

## EDCD discovery

Desktop loader policy. Local kit observations, 2026-12-15 (single source,
SHA-1 identifiers only). The SSF launcher
`3d5ee3c13de4627ff5cd9345ec5ede66a31ba41c` has the EDCD module name at
$3C0, no RBF and a data/audio disc. Its instructions pair a cartridge
ending in `_EDCD.32X` with a disc ending in `_MegaEverDrivePro.cue`.
For a loose 32X cartridge with that module and SSF header, prefer a saved
tray, then a same-stem CUE, then this suffix convention. Stage the disc
in 32X CD Mode 1 with the PRO mapper. Never pick an unrelated nearby CUE.

The same module occurs with separate FPGA bitstreams in
`11c88e6fa2b2515e6a1425185c017de71030330e` and
`d3c523de3480adb6e447f23c27ecba7868171b34`. Suppress automatic tray
discovery for a folder RBF or per-image model declaration. The latter
kit's RBF matches the [published cartfx-hur v4 digest](https://raw.githubusercontent.com/MicroNut99/CD32X-BootCamp/main/cartfx/quartus/RBF_SHA256.txt)
(direct file comparison). The former has ORFX indicators, but the
bitstream revision is unconfirmed. Neither observation establishes
M92 compatibility. No program digest participates in these decisions.
