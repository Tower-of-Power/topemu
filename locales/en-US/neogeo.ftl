# SPDX-License-Identifier: MPL-2.0
### Neo Geo family.

# Context: Neo Geo Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-neo-fault-start = Start detectors
# Context: Neo Geo Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-neo-fault-stop = Stop detectors
# Context: Neo Geo Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-neo-fault-clear = Clear findings
# Context: Neo Geo Guest faults panel: hint while the detectors are off. Room: one or two lines.
debug-neo-fault-hint = Run or step after starting the detectors to find hardware faults.
# Context: Neo Geo Guest faults panel: note while the detectors are on. Room: one or two lines.
debug-neo-fault-coverage = Each rule keeps one finding and counts repeats. Stopping forgets the findings.
# Context: Neo Geo Guest faults panel: how many times the detectors lost sight of the game, for example after loading a state. Room: one line.
debug-neo-fault-gaps = Observation gaps: { $count }
# Context: Neo Geo Guest faults panel: empty state while the detectors run. Room: one line.
debug-neo-fault-empty = Nothing found yet.
# Context: Neo Geo Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-neo-fault-copy = Copy prompt
# Context: Neo Geo Guest faults panel: $pc is the hex address of the CPU instruction behind a finding. Followed by the number of occurrences. Room: ~32 characters.
debug-neo-fault-pc = 68000 instruction { $pc }
# Context: Neo Geo Guest faults panel: how often a finding happened. Room: ~32 characters.
debug-neo-fault-count = Occurrences: { $count }
# Context: Question ending the copied prompt for a finding; read by an AI assistant. Room: a paragraph.
debug-neo-fault-prompt = Help me trace the cause of this Neo Geo finding and suggest a change if needed.
# Context: Neo Geo Guest faults panel, title: the game used the video memory ports too quickly. Room: ~48 characters.
debug-neo-fault-vram-spacing = VRAM accesses too close together
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): all three values are CPU cycle counts; $bound is the minimum SNK documents. Register and chip names stay as written. Room: a paragraph.
debug-neo-fault-vram-spacing-text = The 68000 used the LSPC video memory ports again after { $measured } CPU cycles. SNK documents a minimum of { $bound }. Shortest interval seen: { $worst }. Real hardware may lose the access.
# Context: Neo Geo Guest faults panel, title: the reset timer that the game must keep restarting nearly ran out. Room: ~48 characters.
debug-neo-fault-watchdog = Watchdog close to a reset
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): both values are percentages of the timer period. Room: a paragraph.
debug-neo-fault-watchdog-text = The game left the watchdog running for { $percent }% of its period. Longest wait seen: { $worst }%. Write to $300001 more often, or the console resets.
# Context: Neo Geo Guest faults panel, title: too many sprites on one line of the picture. Room: ~48 characters.
debug-neo-fault-sprites = Too many sprites on a line
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $worst is the highest number of sprites, $line the picture line, $bound the hardware limit. Room: a paragraph.
debug-neo-fault-sprites-text = Up to { $worst } sprites covered picture line { $line }. The hardware draws the first { $bound } and drops the rest.
# Context: Neo Geo Guest faults panel, title: a sound command may not have been noticed. Room: ~48 characters.
debug-neo-fault-command = Sound command sent with the NMI off
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $value is the command byte in hex. NMI is the name of a CPU signal. Room: a paragraph.
debug-neo-fault-command-text = The 68000 sent sound command { $value } while the Z80 had its NMI disabled, so the command did not interrupt the sound program. Check that the sound program is ready first.
# Context: Neo Geo Guest faults panel, title: a write to a video chip register had no effect. LSPC is the chip name. Room: ~48 characters.
debug-neo-fault-low-byte = Byte write to half an LSPC register
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is the hex address of the ignored write. Room: a paragraph.
debug-neo-fault-low-byte-text = The 68000 wrote a byte to { $address }, the low half of an LSPC register. The chip ignores that write. Write the whole register as a word.
# Context: Neo Geo Guest faults panel, title: the game changed or read colours while the picture was drawn. Room: ~48 characters.
debug-neo-fault-palette = Palette used while the picture is drawn
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is a hex address, $line the picture line. Room: a paragraph.
debug-neo-fault-palette-text = The 68000 used palette RAM at { $address } on picture line { $line }. On the console, the colour can flash on the screen for a moment. Update the palette during vertical blanking.
# Context: Neo Geo Guest faults panel, title: the game read an address where no hardware answers. Room: ~48 characters.
debug-neo-fault-open = Read of an address that nothing drives
# Context: Neo Geo Guest faults panel, description (also in the copied prompt): $address is a hex address. Room: a paragraph.
debug-neo-fault-open-text = The 68000 read { $address }, which no device answers. Emulators return different values for it, and what a console returns is not confirmed. Check the pointer, or keep a copy of write-only registers in RAM.
