# SPDX-License-Identifier: MPL-2.0
### Text specific to the Fairchild Channel F.

# Context: BIOS page and launch-failure text: name of the first of the two system ROM chips of the Channel F. Room: ~40 characters.
settings-bios-slot-channelf-1 = Channel F first firmware ROM
# Context: BIOS page and launch-failure text: name of the second of the two system ROM chips of the Channel F. Room: ~40 characters.
settings-bios-slot-channelf-2 = Channel F second firmware ROM
# Context: One ROM chip in error-channelf-firmware-missing and error-channelf-firmware-unusable; $slot is the slot's name, $size is a plain number, $images holds chip names with their SHA-1, separated by slashes: any one of them will do. Room: a line.
error-channelf-firmware-image = { $slot }, { $size } bytes: { $images }
# Context: Launch-failure reason: one or both of the Channel F's ROM images were not found; $images lists them, each as error-channelf-firmware-image. Room: a paragraph.
error-channelf-firmware-missing = Channel F games need the console's own two ROM images. Not found: { $images }. Add them in Settings → BIOS.
# Context: Launch-failure reason: the file chosen for a Channel F ROM slot cannot be used; $image is error-channelf-firmware-image and $detail a technical sentence. Room: a paragraph.
error-channelf-firmware-unusable = The file chosen for this Channel F ROM image cannot be used: { $image }. Choose the right one in Settings → BIOS. { $detail }
# Context: Launch-failure reason: the cartridge file holds no program. Room: a paragraph.
error-channelf-cart-empty = This file holds no cartridge program.
# Context: Launch-failure reason: the cartridge file is longer than any Channel F cartridge can be. Room: a paragraph.
error-channelf-cart-size = This file is too large for a Channel F cartridge.
# Context: Launch-failure reason: a cartridge file in the .chf container ends too early or contradicts itself. Room: a paragraph.
error-channelf-cart-damaged = This cartridge file is damaged or incomplete.
# Context: Launch-failure reason: the .chf file asks for a cartridge board, a chip or a format version that TopEmu does not know. Room: a paragraph.
error-channelf-cart-board = This cartridge file asks for a cartridge board that is not emulated.
# Context: Library, title of the Fairchild Channel F with no cartridge in it: the two games in its firmware. The names are those of the games: keep them. Room: ~60 characters, cut at the end if longer.
game-channelf-empty = Built-in games: Tennis, Hockey

# Context: Channel F debugger. Tab for the F8 CPU and address registers.
debug-channelf-processor = F8 registers
# Context: Channel F debugger. Tab for the bus log. ROMC is a signal name.
debug-channelf-romc = ROMC trace
# Context: Channel F debugger. Tab for the stored picture and write circuit.
debug-channelf-video = Frame buffer
# Context: Channel F debugger. Tab for the four ports, controllers and tone circuit.
debug-channelf-ports = Ports and sound
# Context: Channel F debugger. Bus driver column when no device drives the data lines.
debug-channelf-undriven = Open bus
# Context: Channel F debugger. Bus driver column when several devices drive the data lines.
debug-channelf-conflict = Conflict
# Context: Channel F debugger. Column for a chip that owns registers or drives the bus.
debug-channelf-device = Device
# Context: Channel F debugger. No unique opcode address can be recovered at this cut.
debug-channelf-no-fetch = Fetch address unavailable
# Context: Channel F debugger. Warning above the per-device counters when the copies differ.
debug-channelf-divergent = The devices disagree on PC0.
# Context: Channel F debugger. Heading above the 64 scratchpad bytes. ISAR points to one byte.
debug-channelf-scratch = Scratchpad · ISAR highlighted
# Context: Channel F debugger. Precedes a hexadecimal byte index in the scratchpad.
debug-channelf-watch-scratch = Stop on write to byte
# Context: Channel F debugger. Precedes a five-bit bus state code in hex.
debug-channelf-watch-romc = Stop on ROMC state
# Context: Channel F debugger. Precedes the port number in hex.
debug-channelf-watch-port = Stop on write to port
# Context: Channel F debugger. Button to create a debugger rule at the selected address.
debug-channelf-add-stop = Add breakpoint
# Context: Channel F debugger. Checkbox that enables ROMC cycle capture.
debug-channelf-record = Record cycles
# Context: Channel F debugger. Button to discard recorded cycles.
debug-channelf-clear = Clear trace
# Context: Channel F debugger. Caption for the cycle log. Phi counts CPU clocks.
debug-channelf-recent = Latest cycles first · Φ end clock · ΔΦ duration
# Context: Channel F debugger. Port output latch column.
debug-channelf-latch = Latch
# Context: Channel F debugger. Port input column, as a program would read it.
debug-channelf-read = Read
# Context: Channel F debugger. Port 0 bit 6 disables only part of the controller inputs.
debug-channelf-gated = P0.6 blocks P4 and bits 6–7 of P1.
# Context: Channel F debugger. Port 0 bit 6 is clear.
debug-channelf-enabled = Controller buffers enabled
# Context: Channel F debugger. Five console switches in hardware order. One means pressed.
debug-channelf-buttons = Console buttons · 1 pressed
# Context: Channel F debugger. Hand controller bits from 7 to 0. P1 is the right controller and P4 the left.
debug-channelf-switches = P1 right · P4 left · push, pull, twist right, twist left, forward, back, left, right
# Context: Channel F debugger. Vertical counter tap selected by port 5 and digital level.
debug-channelf-tone = Tone tap and level
# Context: Channel F debugger. RC envelope. $charge is a 16.16 hex value and $output is a sample level.
debug-channelf-decay = RC charge { $charge } · Output { $output }
# Context: Channel F debugger. Show the video circuit’s resolved colors.
debug-channelf-colour = Display colors
# Context: Channel F debugger. Show the 2-bit cell values as shades of grey.
debug-channelf-raw = Raw cells
# Context: Channel F debugger. Yellow outline. $x through $x_end and $y through $y_end are inclusive cell coordinates.
debug-channelf-window = Visible area in yellow · X { $x }–{ $x_end } · Y { $y }–{ $y_end }
# Context: Channel F debugger. Current scanline $line and cell row $row.
debug-channelf-counters = Scanline { $line } · Row { $row }
# Context: Channel F debugger. The port 0 write strobe is high.
debug-channelf-strobe = Strobe high · sequencer held in reset
# Context: Channel F debugger. The next retrace will sample the cell latches.
debug-channelf-pending = Write pending at next retrace
# Context: Channel F debugger. No write was requested.
debug-channelf-idle = Write sequencer idle

# Context: Channel F General tab, board and television standard. Room: ~24 characters.
option-channelf-model = Console
    .help = System II requires SL90025.
# Context: Original console, product name. Room: ~32 characters.
option-channelf-model-ntsc = Channel F (NTSC)
# Context: Second console, product name. Room: ~32 characters.
option-channelf-model-system2 = Channel F System II (NTSC)
# Context: First PAL model. Room: ~32 characters.
option-channelf-model-pal = First generation (PAL)
# Context: Second PAL model. Room: ~32 characters.
option-channelf-model-pal2 = Second generation (PAL)
# Context: BIOS page, accepted first firmware chip. Room: a line.
settings-bios-detail-channelf-1 = Use SL31253 or SL90025. System II requires SL90025.
# Context: BIOS page, shared second firmware chip. Room: a line.
settings-bios-detail-channelf-2 = All models require SL31254.
# Context: BIOS page, incompatible first chip selected. Room: a line.
settings-bios-channelf-system2 = System II requires SL90025.
# Context: Reason a RAM cheat cannot be enabled on this Channel F cartridge. Room: two lines.
cheats-channelf-unmounted = This cartridge has no writable RAM at that address.

# Context: Console firmware machine in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-machine-channelf = Channel F
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-channelf-original = first generation
# Context: Console firmware model in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-model-channelf-system2 = System II
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-channelf-ntsc = NTSC
# Context: Console firmware region in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-region-channelf-pal = PAL
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-channelf-channelf-1 = ROM 1
# Context: Console firmware role in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-role-channelf-channelf-2 = ROM 2
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-channelf-sl31253 = SL31253 + SL31254
# Context: Console firmware revision in the launch error for a missing or mismatched ROM. Room: ~40 characters.
firmware-revision-channelf-sl90025 = SL90025 + SL31254
