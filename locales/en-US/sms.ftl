# SPDX-License-Identifier: MPL-2.0
### Master System.

# Context: Master System General tab, the TV standard the console runs at (60 or 50 fields a second). Room: ~24 characters.
option-sms-tv = Video standard
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-sms-tv-ntsc = NTSC
# Context: Video standard choice; a TV standard name, usually left untranslated. Room: ~32 characters.
option-sms-tv-pal = PAL
# Context: Master System Guest faults panel: button that turns the fault detectors on. Room: ~24 characters.
debug-sms-fault-start = Start detectors
# Context: Master System Guest faults panel: button that turns the fault detectors off. Room: ~24 characters.
debug-sms-fault-stop = Stop detectors
# Context: Master System Guest faults panel: button that empties the list of findings. Room: ~24 characters.
debug-sms-fault-clear = Clear findings
# Context: Master System Guest faults panel: hint while the detectors are off. Room: one or two lines.
debug-sms-fault-hint = Run or step after starting the detectors to find hardware faults.
# Context: Master System Guest faults panel: note while the detectors are on. Room: one or two lines.
debug-sms-fault-coverage = Each rule keeps one finding and counts repeats. Stopping forgets the findings.
# Context: Master System Guest faults panel: empty state while the detectors run. Room: one line.
debug-sms-fault-empty = Nothing found yet.
# Context: Master System Guest faults panel: button under a finding that copies a question for an AI assistant. Room: ~24 characters.
debug-sms-fault-copy = Copy prompt
# Context: Master System Guest faults panel: $pc is the hex address of the CPU instruction behind a finding. Followed by the number of occurrences. Room: ~32 characters.
debug-sms-fault-pc = Z80 instruction { $pc }
# Context: Master System Guest faults panel: how often a finding happened. Room: ~32 characters.
debug-sms-fault-count = Occurrences: { $count }
# Context: Question ending the copied prompt for a finding; read by an AI assistant. The panel also serves the Game Gear. Room: a paragraph.
debug-sms-fault-prompt = Help me trace the cause of this Master System or Game Gear finding and suggest a change if needed.
# Context: Master System Guest faults panel, title: the game sent data to the video chip too quickly. Room: ~48 characters.
debug-sms-fault-spacing = VDP data sent too fast
# Context: Master System Guest faults panel, description (also in the copied prompt): $line is a picture line; the other values are CPU cycle counts, with $bound the minimum Sega documents. VDP is the video chip. Room: a paragraph.
debug-sms-fault-spacing-text = On picture line { $line }, the Z80 used the VDP data port again after { $measured } cycles. Sega documents a minimum of { $bound } while the picture is drawn. Shortest interval seen: { $worst }. Real hardware may lose the data. Transfer it in vertical blank, or slow the loop down.
# Context: Master System Guest faults panel, title: the game changed colours while the picture was drawn. Room: ~48 characters.
debug-sms-fault-palette = Palette changed inside the picture
# Context: Master System Guest faults panel, description (also in the copied prompt): $line and $column are the position in the picture. Room: a paragraph.
debug-sms-fault-palette-text = On picture line { $line }, near pixel { $column }, the Z80 wrote to colour memory. Sega's Game Gear manual says that a palette write while the picture is drawn makes it flicker. The colour is stored. Write the palette in vertical or horizontal blanking.
# Context: Master System Guest faults panel, title: the game read an I/O port that no device on this console answers. Room: ~48 characters.
debug-sms-fault-port = Read a port that nothing answers
# Context: Master System Guest faults panel, description (also in the copied prompt): $port is a hexadecimal port number such as $DE. $DC and $DD are port numbers, keep them. Room: a paragraph.
debug-sms-fault-port-text = The Z80 read I/O port { $port }, which no device answers on this console. The value depends on the console model, so the game can behave differently on real hardware. Read the pads at $DC and $DD.

# Context: Input for the SG-1000 Graphic Board, shown after its name in the cartridge menu. Room: ~26 characters.
control-sg-tablet-pen = Pen (mouse or touch)
