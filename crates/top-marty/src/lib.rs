// SPDX-License-Identifier: MPL-2.0
//! # Fujitsu FM Towns Marty, board logic
//!
//! Used in: FM Towns Marty, Marty 2, Car Marty.
//!
//! **State.** The crate holds the clock grid, the memories with their map, the
//! I/O decoder and the firmware layout. The devices arrive with the tickets of
//! `docs/research/marty/plan.md`.
//!
//! # Overview
//!
//! The console is a reduced FM Towns computer: a 16 MHz 80386SX with 2 MiB of
//! memory (4 MiB with the card), 512 KiB of video memory, a sprite engine that
//! draws into video memory, an FM chip, an eight-channel PCM chip, a CD-ROM
//! drive, a floppy drive and an IC card slot. The picture is always a television field. The
//! processor, the support chips and the FM chip are separate crates that know
//! nothing about this board.
//!
//! # Modules
//!
//! | Module | Content |
//! |---|---|
//! | [`clock`] | tick grid, periods, exact divider |
//! | [`map`] | physical memory map and its switches |
//! | [`memory`] | memories, firmware windows, protections, bus cycles |
//! | [`port`] | owner of each I/O port |
//! | [`bus`] | length of the bus cycles, when the DMA controller has the bus |
//! | [`system`] | reset, power, identification, latches, mapping and settings ports |
//! | [`interrupt`] | interrupt lines, the two controllers, vertical interrupt |
//! | [`timers`] | timer channels, free-running counter, second interval timer, wait port |
//! | [`rtc`] | clock chip: its two ports and its crystal |
//! | [`dma`] | DMA controller, its two devices, the high address byte |
//! | [`cd`] | CD controller: commands, reads, table of contents, audio play |
//! | [`floppy`] | floppy controller and its ports, the drive: head, motor, ready, index, reads, writes |
//! | [`card`] | IC card slot: window, bank, status |
//! | [`pad`] | pad ports, pads, mouse |
//! | [`keyboard`] | keyboard controller, the keyboard: line, answers, keys, repeat |
//! | [`fm`] | FM chip: clock, ports, output samples |
//! | [`pcm`] | PCM chip: clock, registers, wave memory, block interrupts, output samples |
//! | [`sound`] | interrupt line that the two sound chips share |
//! | [`video`] | television field generator, display controller, pixels of a layer, output control and palettes, access to video memory |
//! | [`firmware`] | parts, packagings, a manifest per model |
//! | [`enhance`] | opt-in enhancements: sprite limit off, faster CD, higher processor clock |
//!
//! # Behaviour and quirks
//!
//! Numbers point to the research note \[1], which has the sources of each
//! claim. `FMT` and `Geartowns` are its keys \[2] and \[3]; they have one
//! author and count as one voice.
//!
//! 1. **Low memory.** Port `0404h` bit 7 clear shows the FM-R windows at
//!    `C0000h`-`EFFFFh`. Inside that view, `D0000h`-`D9FFFh` answers only when
//!    port `0480h` bit 0 is set, and `DA000h`-`EFFFFh` never does.
//!    `consensus` \[3]\[4].
//! 2. **System ROM window.** `F8000h` shows the last 32 KiB of the system ROM
//!    until port `0480h` bit 1 is set. `F0000h`-`F7FFFh` is always memory.
//!    `consensus` \[3]\[4].
//! 3. **Two battery-backed memories.** The settings memory is at `F40000h`,
//!    8 KiB, `consensus` \[2]\[4]; its first 2 KiB are also at the even ports
//!    from `3000h`, `single-source (FMT)`. The backup memory is at `F42000h`,
//!    24 KiB, on the console only, `single-source (Geartowns)`.
//! 4. **Backup protection.** Bits 1, 2 and 3 of port `0486h` stop writes to
//!    the first, second and third 8 KiB of the backup memory.
//!    `single-source (Geartowns)`.
//! 5. **Console addresses.** The operating system ROM is at `600000h` and the
//!    extension ROM at `680000h`; the 24-bit computers place the first at
//!    `E00000h`. `consensus` \[3]\[4]\[5].
//! 6. **Field.** Its period is 16 683 µs in every display mode that \[2]
//!    checks, `single-source (FMT)`. The clock of 270/11 MHz and the 262.5 lines
//!    of 1560 clocks are `inferred` from that period.
//! 7. **Open bus** reads as ones, in memory and on ports.
//!    `consensus` \[3]\[4].
//!
//! 8. **End of the extension ROM.** Nothing answers from `880000h`,
//!    `consensus` \[4]\[5]. Geartowns reads zeros there for 512 KiB more.
//! 9. **FM-R registers** answer at `CFF80h` in memory and at ports `FF80h` and
//!    up. `consensus` \[3]\[4].
//!
//! 10. **Interrupt vector protection.** While port `0020h` bit 7 is set, the
//!     bytes `08h`-`0Bh` ignore processor and DMA writes. The other byte of a
//!     word or doubleword that crosses their edge is written.
//!     `single-source (FMT)`.
//! 11. **Text window.** `C8000h`-`CAFFFh` is the start of the sprite memory.
//!     With `CFF99h` bit 0 set, `CA000h` shows the 8x8 font (`3D000h` in the
//!     font ROM), `CB000h` the 8x16 font (`3D800h`), and `C9000h`-`C9FFFh`
//!     reads as ones; writes still reach the sprite memory and set the flag of
//!     port `05C8h`. `single-source (Geartowns)`.
//! 12. **Wave memory lane.** The window at `F80000h` is on the low byte lane:
//!     a word cycle moves the even byte only. `single-source (FMT)`. Byte
//!     cycles work at any address, `single-source (Geartowns)`. The high
//!     byte of a word read is `00h`, `single-source (Geartowns)`; the test
//!     also accepts `88h`.
//!
//! 13. **Reset and power.** Port `0020h` bit 0 resets the processor and bit 6,
//!     also at `0022h`, switches the console off. The read gives the causes
//!     since the last read, bit 0 for software and bit 1 for a processor
//!     shutdown. `official` for the computers \[1], `single-source
//!     (Geartowns)` for the console. A processor reset also puts the map
//!     switches, the dictionary bank and the font window back to zero; the
//!     memories, the protections and the devices keep their state.
//!     `single-source (Geartowns)`.
//! 14. **Identification.** `0030h` reads `03h` and `0031h` reads `4Ah`,
//!     `consensus`. Bit 7 of `0031h` is one in the first 300 µs,
//!     `single-source (Geartowns)`.
//! 15. **Serial identification.** 256 bits at `0032h`, the last byte of the
//!     dump first and each byte from its lowest bit. A falling reset goes to
//!     the first bit, a rising clock to the next. Without a dump the board
//!     shows the maker, the machine and a serial number of zero. The data line
//!     keeps the current bit while the ROM is not selected.
//!     `single-source (Geartowns)`; the pins are `official` for the
//!     computers \[1].
//! 16. **Capability bits.** `0024h` reads `2Fh`, `0025h` `7Fh`, `05EDh` the 16
//!     clocks of the wait port, `single-source (Geartowns)`. `0028h` bit 0
//!     masks the non-maskable interrupt and the other bits read as ones,
//!     `single-source (FMT)`; bit 0 reads back what was written,
//!     `single-source (Geartowns)`.
//! 17. **Second interval timer.** `006Ah` and `006Bh` hold a period in
//!     microseconds and read it back. Clearing bit 7 of `0068h` starts a full
//!     interval; each end requests interrupt 0. A new period waits for the
//!     next interval, and disabling drops the request. Reading `0068h` ends
//!     the request (bit 6). `single-source (FMT)`. Bit 5 reports another end
//!     while the request waited: the test reads `60h` after two more ends,
//!     the rule is `single-source (Geartowns)`.
//! 18. **Wait port.** A write to `006Ch` lasts 1 µs; a read is like that of
//!     any other port. `single-source (FMT)`: in a loop, a write is 0.58 to 0.68 µs
//!     longer than one at a port without an owner.
//! 19. **Interrupt lines** \[1, section 6]. Two controllers in cascade through
//!     line 7. The timers share line 0, which stays high until none of them
//!     requests. The vertical interrupt, line 11, holds until a write to
//!     `05CAh`, `single-source (FMT)`.
//! 20. **Timer interrupt control**, port `0060h` \[1, section 5]. Channels 0
//!     and 1 each set a timeout when their output rises. A write with bit 7
//!     clears the timeout of channel 0. A write to the counter of channel 1
//!     clears its own, `official`; so does a mode that leaves its output low,
//!     and it is set at power-on, both `single-source (Geartowns)`. An enable
//!     bit lets a timeout request, and does not change it.
//! 21. **Sync status**, port `FDA0h`. Bit 0 is one in vertical sync, the first
//!     191 µs of the field, and bit 1 is zero in horizontal sync,
//!     `single-source (FMT)`. The vertical interrupt rises with bit 0. The
//!     field runs at the same rate whether the display controller is set or
//!     stopped, `single-source (FMT)`. Horizontal sync lasts 116 video clocks,
//!     and lines run on from one field to the next, so every second field
//!     starts in the middle of a line, both `single-source (Geartowns)`.
//! 22. **DMA addresses.** Port `00A7h` holds address bits 31-24, one byte for
//!     each channel, and reads back. The high bytes that the computers use for
//!     devices go to the console's windows: `80h` video memory, `81h` sprite
//!     memory, `40h` expansion, `C0h` IC card, `C2h` ROM, settings and wave
//!     memory. Other values are ignored, which takes `FFFC0000h` to the system
//!     ROM. The controller does not carry into this byte.
//!     `single-source (Geartowns)`; the list is `consensus` \[3]\[4]. Channels 0
//!     and 3 are the floppy and the CD, `official`; 1 and 2 have no device.
//! 23. **CD commands.** The drive takes a command when it has the command byte
//!     and eight parameters, in either order; a ninth parameter pushes the
//!     first one out. The table of contents needs no parameter. Bit 5 asks for
//!     answers and bit 6 for the interrupt with them, `consensus` \[3]\[4]. A
//!     command written before the last request is cleared keeps those two bits
//!     of the command before it, `consensus` \[3]\[4].
//! 24. **CD answer time.** Commands `80h`, `81h`, `85h` and `87h` answer after
//!     1.5 ms and the others after 2 ms, `single-source (Geartowns)`. The ready
//!     bit is zero until then. A command that comes earlier takes the place of
//!     the one that waits, which never answers, `consensus` \[3]\[4].
//! 25. **CD answers.** A missing disc gives `00 09`. A changed disc gives
//!     `21 08` once, in one packet, `single-source (Marty_MiSTer)`; for `80h`,
//!     Geartowns adds a second packet, `00 00`, for one computer driver. An
//!     open lid is a missing disc, and its closing a changed one, `inferred`. An
//!     unknown command, `9Fh`, and `87h` without a pause get `01` and the state,
//!     `86h` and `1Fh` get `00` and the state, `single-source (FMT)`. The state
//!     is `00` until a command moves the head, `single-source (Geartowns)`.
//! 26. **CD request.** Status bit 7 rises with the answer and again with each
//!     packet that is left when one was read, if the last command asked for the
//!     interrupt; control bit 7 or a reset clears it. `consensus` \[3]\[4]. A
//!     sector sets it without the interrupt line if the command did not ask for
//!     that, `single-source (Geartowns)`.
//! 27. **Display controller registers.** The index has five bits. The
//!     registers keep all 16 bits, `single-source (Geartowns)`. The high byte of
//!     register `1Eh` is live: the display windows, the field and the syncs,
//!     `official` \[1, section 7.2]. The syncs are those of the television
//!     field, `single-source (Geartowns)`.
//! 28. **Start and timing.** The controller does not make the television
//!     field: a start joins the field that runs, `single-source (FMT)`. The
//!     counters run on after a stop, which only blanks the picture. The line
//!     length, the parity of the field length and the dot clock take effect at
//!     the next field; the windows and the first half line at once.
//!     `single-source (Geartowns)`. Bit 0 of the line length register counts
//!     as one, `official`.
//! 29. **24 and 31 kHz modes.** From a line rate of 23 600 Hz, two controller
//!     lines pass in one television line, and the counters start 22 television
//!     lines into the field. The horizontal window bits of register `1Eh` follow
//!     the line that shows, which takes the whole television line, and the
//!     window and field bits are zero until the counters start. The field bit
//!     alternates only if the field has an odd number of half lines; below that
//!     rate it always does.
//!     `single-source (Geartowns)`, U-4704.
//! 30. **Display windows.** A layer does not show in horizontal sync or after
//!     the end of the line; the window bits of register `1Eh` follow the
//!     programmed edges. `single-source (Geartowns)`.
//! 31. **One-layer view.** The layer reads four bytes of page 0, then four of
//!     page 1, `consensus` \[3]\[4]. A unit of the address registers is eight
//!     bytes there and four in a two-layer mode, `official`.
//! 32. **Fetch start.** A layer takes its start address and its fetch start
//!     when its window opens: a later write waits for the next field. A write
//!     compares the beam with the window as it is then programmed. The line
//!     offset, the zoom and the field offset act at once.
//!     `single-source (Geartowns)`.
//! 33. **Rows.** The first pixel of a row is at the fetch start. One before the
//!     window hides the pixels that pass before it opens, and one inside the
//!     window leaves the clocks before it without the layer. The second field
//!     of a picture adds the field offset. Without the carry bit, a row wraps
//!     in its block of 256 units. `consensus` \[3]\[4].
//! 34. **Output control.** Port `0448h` has two bits, and all four registers
//!     read back. Register 0 selects the layers: with bit 4 set, `1` is 16
//!     colours and `3` direct colour in the two bits of each layer; with bit 4
//!     clear, `Ah` is 256 colours and `Fh` direct colour. Other values turn the
//!     layer off. `single-source (Geartowns)`. Port `FDA0h` has bits 3 and 2 for
//!     layer 0, 1 and 0 for layer 1; one of the two shows it, `consensus` \[3]\[4].
//! 35. **Palette ports.** Bits 5 and 4 of output control register 1 select the
//!     palette: `0` and `2` the 16 colours of layers 0 and 1, `1` and `3` the
//!     256 colours. The low half of a component of the 16-colour palettes reads
//!     as zero. The digital palette of the FM-R changes no picture; bit 7 of
//!     port `044Ch` reports a write to it, until it is read.
//!     `consensus` \[3]\[4].
//! 36. **Priority.** Bit 0 of output control register 1 is the layer in front.
//!     The layer behind has no transparent pixels, even where the one in front
//!     is off, and nor has a one-layer mode: they show their colour.
//!     `consensus` \[3]\[4].
//! 37. **Write mask.** Two registers of 16 bits, behind port `0458h`, give one
//!     mask bit for each bit of a 32-bit group; a zero keeps the bit in memory.
//!     It covers writes through both linear windows, and all bits are ones at
//!     power-on. `consensus` \[3]\[4].
//! 38. **Video memory waits.** They are in quirk 94.
//! 39. **Lines of the picture.** A 15 kHz mode shows each line in both fields,
//!     the second with the field offset. A 24 or 31 kHz mode shows every other
//!     line of the controller in each field, `single-source (Geartowns)`; that
//!     the field from the middle of a television line has the later ones is a
//!     `choice`. In a high-rate mode with the dot clock of the 31 kHz modes, a
//!     palette write shows 17 television lines below the beam,
//!     `single-source (Geartowns)`, U-4704.
//! 40. **CD reads.** The parameters are the first and the last frame, each as
//!     minute, second and frame in decimal digits, counted from 150 frames
//!     before the first sector. `02h` gives the 2048 bytes after the header,
//!     `01h` the 2336 bytes after it, and `03h` the 2340 bytes from it on,
//!     `consensus` \[3]\[4]. The answer `00` and the state comes even if bit 5
//!     does not ask for it, then `22 02` for each sector and `06 02` at the
//!     end, `single-source (Geartowns)`. Port `04C6h` starts the transfer of
//!     the sector that is ready: bit 4 by DMA, bit 3 by the processor, and DMA
//!     if both are set. The controller ends it after the last byte; a DMA count
//!     that ends sooner drops the rest. Only DMA sets status bit 6, with its
//!     own enable and clear. `single-source (Geartowns)`.
//! 41. **CD buffer.** The pickup reads a sector each 1/75 s and stops when the
//!     8 KiB buffer holds three whole ones. A place that gets free starts it
//!     again, one sector time later. The next packet comes 1 ms after a
//!     transfer or when its sector arrives. `single-source (Geartowns)`.
//! 42. **End of a read.** `06 02` comes 0.8 ms after the packet of the last
//!     sector, also if nobody took that sector. Its request then waits for the
//!     end of the transfer, and the packet itself waits for a processor
//!     transfer that has begun. A last transfer that ends sooner puts the
//!     packet 1 ms after its own end. `single-source (Geartowns)`.
//! 43. **CD errors.** A sector whose transfer does not start in 0.1 s is lost:
//!     the queue is emptied and gets `21 0F`, and the read stops. The last
//!     sector has no such limit. A read that starts after the last track gets
//!     `21 80` after 2.65 s, and a sector that cannot be read or is audio after
//!     two turns of the disc. One that starts before frame 150 gets no more
//!     answer, and one without a disc gets `21 09`. `single-source (Geartowns)`.
//! 44. **FM ports.** `04D8h` gives the live status and latches it. The other
//!     three ports give the latch, for about 30 s, and then zero. A data write
//!     makes the chip busy for 24 µs, quirk 45; an address write does not.
//!     `single-source (FMT)`; the 30 s are `single-source (Geartowns)`.
//! 45. **FM clock.** The chip runs at 8 MHz, so a sample lasts 144 clocks,
//!     18 µs. It takes a write at the end of a slot of 0.75 µs: an address and
//!     its data in the same slot would both see the data (`inferred`). Two port
//!     writes of the processor are further apart. The busy flag shows
//!     0.75 to 1.5 µs after the write and lasts 32 slots, so a read right after
//!     a write can miss it, U-4739.
//! 46. **PCM ports.** Registers 0 to 8 of the chip are at `04F0h`-`04F8h`,
//!     `consensus` \[3]\[4], and read as `FFh`, `single-source (FMT)`. The chip runs at 8 MHz, so a
//!     sample lasts 384 clocks, 48 µs. `single-source (FMT)`. The behaviour of
//!     the chip is in `top_audio::rf5c68`.
//! 47. **Wave memory.** The window shows 4 KiB of the 64 KiB; the bank is in
//!     the chip. It reads as `FFh` while the chip runs, and a write always
//!     works: `single-source (Geartowns)`. The memory holds `FFh` at power-on
//!     and keeps its content in a reset, `consensus` \[3]\[4].
//! 48. **PCM interrupts.** Port `04EBh` has one flag for each 8 KiB of wave
//!     memory. It rises when a channel leaves a 4 KiB block of that region and
//!     the bit of port `04EAh` is set at that moment, `official`; \[2] agrees.
//!     A read of the flags clears them, `official`, and a write does nothing,
//!     `consensus` \[3]\[4]. The mask reads back, `single-source (FMT)`. What
//!     counts as leaving is in `top_audio::rf5c68`.
//! 49. **Sound interrupt.** Line 13 is high while a timer flag of the FM chip or
//!     a PCM flag is set. Port `04E9h` tells which: bit 0 the FM chip, bit 3
//!     the PCM chip, the others zero. `official`; \[2] agrees.
//! 50. **Sound gates.** Port `04D5h` lets FM (bit 1) and PCM (bit 0) pass, and
//!     bit 6 of `04ECh` the whole output with CD audio and the buzzer. All are
//!     closed after a reset. `consensus` \[3]\[4]. They silence only: the chips,
//!     their timers and their interrupts go on, `single-source (Geartowns)`.
//! 51. **Volumes.** `04E0h` and `04E1h` are data and control of the volume of
//!     the line input, which the console does not have. `04E2h` and `04E3h` are
//!     those of CD audio left and right (channels 0 and 1), the microphone and
//!     the modem. FM, PCM and the buzzer pass no volume. `consensus` \[3]\[4].
//! 52. **Levels.** One step of an FM channel is 16 steps of the output. PCM has
//!     5/8 of its scale; CD audio and the buzzer (4096 each side) are 12 dB
//!     down. `single-source (Geartowns)`, from recordings of a Marty 2, U-4707.
//! 53. **Output filters.** PCM passes a low-pass filter of about 4 kHz with
//!     12 dB per octave, `official`. The output is AC coupled near 6.9 Hz,
//!     `single-source (Geartowns)`.
//! 54. **Converter.** It records the mix at 19.2 kHz into a queue of eight
//!     samples, `official`: port `04E7h` gives the oldest, bit 0 of `04E8h`
//!     tells that there is one, `consensus` \[2]\[3], and a write to `04E8h`
//!     empties the queue, `inferred` from the name of the port in \[3]. The mix
//!     is taken behind the gates of `04D5h` and ahead of the one of `04ECh`,
//!     `single-source (Geartowns)`. What a full queue does is U-4741.
//! 55. **Buzzer.** Timer channel 2 sounds while the sound bit of port `0060h` is
//!     set or the switch at `CFF98h` is on: a read there turns it on, a write
//!     turns it off. `consensus` \[3]\[4].
//! 56. **Sprite halves.** The engine draws into one half of page 1 and layer 1
//!     shows the other, or the one of register 6 while the engine is off,
//!     `consensus` \[3]\[4]. With the engine on, the halves change places at the
//!     start of vertical sync, where bit 1 of port `044Ch` rises; bit 0 is the
//!     half that the engine draws. An engine that is still busy there starts
//!     nothing, and the shown half stays. `single-source (FMT)`.
//! 57. **Sprite time.** A transfer clears the half in 59 µs and then takes
//!     68.53 µs for each entry from the first to number 1023, whatever they
//!     hold. The console was measured at 55 to 65 and 68.4 to 68.9 µs,
//!     `single-source (FMT)`. So 242 entries fit in a field, without the
//!     slow-down of quirk 66.
//! 58. **Sprite registers.** Register 6 takes its bit in bit 7 and gives it in
//!     bit 4, `single-source (FMT)`; its bit 3 is U-4742. The first entry and
//!     the enable count from the next transfer on, `consensus` \[3]\[4]. The
//!     first two lines of the half are the pattern that clears the rest,
//!     U-4702.
//! 59. **Plane window.** Byte n at `C0000h` has one bit of the eight pixels at
//!     byte 4n of page 0, the first pixel in bit 7; bit 4 of `CFF83h` moves the
//!     window 128 KiB on. `CFF81h` selects the plane of a read in bits 7-6 and
//!     the planes of a write in bits 3-0. The write mask of port `0458h` has no
//!     effect here. `consensus` \[3]\[4].
//! 60. **FM-R display register.** Bits 2-0 and 5 of `CFF82h` show the planes of
//!     layer 0 in 16 colours: a pixel without a bit that shows has colour 0,
//!     which is transparent in the layer in front. Bit 4 shows the second half
//!     of page 0; in a one-layer mode the bytes of page 1 stay. `consensus`
//!     \[3]\[4]. What then shows in place of the second half is U-4744.
//! 61. **FM-R registers.** Those at `CFF80h` are the ones at port `FF80h`.
//!     `CFF86h` has vertical sync in bit 2 and one in bit 4, `consensus`
//!     \[3]\[4]. What the others read is U-4743. A processor reset keeps
//!     `CFF82h`, `single-source (Geartowns)`.
//! 62. **Font port.** A JIS code at `CFF94h` (high byte) and `CFF95h` selects a
//!     character of the font ROM, and the low byte goes back to its first row.
//!     `CFF96h` and `CFF97h` read the left and the right half of the row; a
//!     read of the right one steps to the next of the 16 rows. `CFF94h` reads
//!     `80h`, the second level of kanji is present, `single-source
//!     (Geartowns)`, U-4743. Each character has 32
//!     bytes. Codes below `28h` come first, in blocks of 32 by 8 with the
//!     second and the third exchanged; the kanji start at character `400h` in
//!     blocks of 32 by 16. `consensus` \[3]\[4]. The codes from `7060h` on
//!     would then lie behind the ROM: these, codes outside the font and a write
//!     to `CFF97h` are U-4746.
//! 63. **Text flag.** A read of port `05C8h` tells whether the text window was
//!     written since the last one, and clears that, `consensus` \[3]\[4]. The
//!     bits other than bit 7, and a write to `CB000h`, are U-4745.
//! 64. **Sprite entry.** X, Y, attributes and colour, a word each, `official`
//!     \[1]. Coordinates wrap at 512, and only the pixels on lines 2 to 255 and
//!     columns 0 to 255 are drawn (lines 0 and 1: U-4702). Bit 14 of the
//!     attributes exchanges the axes of the pattern, then bits 13 and 12 mirror
//!     the picture in X and Y, then bits 10 and 11 halve it in X and Y; of the
//!     pixels that fall on one place the last opaque one in the order of the
//!     pattern stays. With a colour table, colour 0 is transparent; in direct colour
//!     bit 15 of the pixel makes it so. Bit 15 of what is drawn is bit 14 of the
//!     colour word. `consensus` \[3]\[4]. Later entries cover earlier ones,
//!     U-4701; the number of a direct pattern is U-4748.
//! 65. **Sprite drawing time.** The engine reads an entry when its time starts
//!     and spreads the pixels over that time, so new offsets move the pixels
//!     still to come. `single-source (Geartowns)`, U-4747.
//! 66. **Sprite slow-down.** A processor cycle on video memory or sprite memory
//!     holds a transfer back, a write longer than a read. A console lost 0.6 to
//!     1.1 ms to a loop of reads and 2.3 to 3.0 ms to one of writes in 26 ms,
//!     `single-source (FMT)`. The time of a cycle is fitted to that,
//!     `single-source (Geartowns)`. So is the time of a byte that the layers
//!     fetch, taken at the end of each line: 190/65536 of a clock at 15 kHz and
//!     1000/65536 at 24 and 31 kHz, also for a layer that port `FDA0h` hides.
//!     Other users of the memory are U-4749.
//! 67. **CD play.** Command `04h` plays from its first position to the frame
//!     before its second one. A seventh parameter of 1 repeats that. The
//!     command empties the queue and answers with the state that it found. A
//!     start in a data track plays nothing, and data after audio is silent.
//!     The next command waits until the sound starts. The end gives `07 01`,
//!     but not when the range repeats. A read stops the play and takes that
//!     packet out of the queue. `single-source (Geartowns)`; the end with and
//!     without repeat is `single-source (FMT)`.
//! 68. **CD stop and pause.** A stop, `84h`, answers even if bit 5 does not
//!     ask for it, and gives `11 05` when the disc stands. A pause, `85h`, ends
//!     a read or holds the sound, and gives `12 01`; a pause of nothing gives
//!     no second packet. `87h` goes on at the same sample. A command in between
//!     waits for the end and answers ahead of its packet; a read, a play or the
//!     table of contents drops the `11 05`. `single-source (Geartowns)`; the
//!     packets of a pause and of `87h` are `single-source (FMT)`, and the times
//!     are U-4708.
//! 69. **CD position.** Command `06h` with a first parameter of 1 answers while
//!     audio plays: `18`, control and address, track, index; `19`, the time in
//!     the track; `19 00`, minute and second on the disc; `20`, the frame on
//!     the disc. The time in the track counts down in the gap before index 1,
//!     where the index is 0. Anything else gets `01` and the state, even if bit
//!     5 does not ask for it. `single-source (Geartowns)`; the refusal in a
//!     pause and after the end is `single-source (FMT)`. Higher index numbers
//!     are given as 1.
//! 70. **CD table of contents.** Command `05h` empties the queue and gives two
//!     packets for each entry: `16`, control and address, the point; `17`,
//!     minute, second and frame. The points are `A0h` with the first track,
//!     `A1h` with the last one, `A2h` with the end of the disc, and then each
//!     track with its index 1, all in decimal digits. If bit 5 asks for an
//!     answer, a missing or changed disc gets its one packet instead, without
//!     the interrupt. `consensus` \[3]\[4]. The control and address byte has the
//!     control bits of the track in its high half (pre-emphasis 1, copy
//!     permitted 2, data 4, four channels 8) and 1 in its low half; the three
//!     points before the tracks have those of the first track,
//!     `single-source (Geartowns)`. The FPGA core has a zero address. A disc
//!     that stands turns first, and its entries come one by one,
//!     `single-source (Geartowns)`.
//! 71. **CD drive.** The disc turns at 1.218 m/s under the pickup, with its
//!     first sector at 25 mm and its tracks 1.6 µm apart, so a turn takes 129 ms
//!     there and longer further out. A seek takes 25 ms over less than two
//!     tracks, and otherwise 38 ms and 7.05 ms times the square root of the
//!     tracks. The first sector comes 53 ms after it, but not sooner than 96 ms
//!     after the answer, and then when the frame comes round. A disc that
//!     stands needs 1.9 s first, or 2.2 s for a play. Audio sounds one sector
//!     time before that sector would come, and a repeat makes the same way back
//!     to its start. `single-source (Geartowns)`, fitted to one console, U-4708.
//!     That a controller reset keeps the pickup where it is, and that another
//!     disc puts it at the first sector, is a `choice`.
//! 72. **CD seek.** Command `00h` moves the pickup to its first position. It
//!     empties the queue and answers with the state that it found; when the
//!     pickup is there, `04 01` follows, both only if bit 5 asks for them. The
//!     time of the move counts from the command, or from 2 ms before the end of
//!     a stop or a pause that the command waits for. The question for the state,
//!     `80h`, waits for the pickup and answers after `04 01`,
//!     `single-source (Geartowns)`, from a console. A seek replaces a read, and
//!     one that waits for a stop drops the `11 05`, `single-source (FMT)`; a missing
//!     or changed disc gets its packet without the interrupt, and `04 01` after
//!     it, `single-source (Geartowns)`. That it ends a play is
//!     `single-source (Marty_MiSTer)`; Geartowns plays on. That a position off
//!     the disc leaves the pickup where it is is a `choice`.
//! 73. **CD subcode.** During a play, port `04CDh` gives the symbols of the
//!     subcode, channel P in bit 7. Port `04CCh` has bit 0 for a symbol that
//!     waits and bit 1 for one that was lost, `official` \[1, section 9.1]. A
//!     read of `04CDh` clears both, `single-source (Marty_MiSTer)`; Geartowns
//!     has no subcode and reads zero. The 96 symbols of a frame come 1/7350 s
//!     apart after a gap of two; the time of each, that silent data in a play
//!     gives them too, and that a pause holds them while a stop or a reset keeps
//!     the last one, is a `choice`, U-4750.
//! 74. **Register readback.** Bit 0 of port `FDA4h` lets registers that only
//!     take writes be read: `FDA2h` gives bits 3-0 of `FDA0h`, `CFF88h` gives
//!     `CFF82h` with bit 6 set, `CFF99h` its bit 0, `CFF9Ch` and `CFF9Dh` the
//!     JIS code, and `CFF9Eh` the row, which a write there also sets. With the
//!     switch off they read `FFh`. `FDA4h` itself always reads its bit. All of
//!     it is `single-source (Geartowns)`, U-4751.
//! 75. **CD de-emphasis.** The sound of a track with the pre-emphasis bit goes
//!     through a filter with the 50/15 µs curve. It starts anew at the start
//!     of a play, of each round of a repeat, and after a frame without the
//!     bit. That the console has it is `single-source (Geartowns)`; the filter
//!     is our own, within 0.08 dB of the curve up to 20 kHz, U-4752.
//! 76. **Floppy ports.** The controller is at `0200h`, `0202h`, `0204h` and
//!     `0206h`. Port `0208h` takes the interrupt enable in bit 0, double
//!     density in bit 1, the side in bit 2, the motor in bit 4 and the clock in
//!     bit 5, 2 MHz if it is 0 or 1 MHz, `official` \[1, section 9.2]; the side
//!     that 1 selects is a `choice`, U-4703. It reads ready in bit 1 and the disk
//!     change in bit 0, and zero while no drive is selected. Port `020Ch`
//!     selects a drive with bits 0-3, of which the lowest counts, and bit 6 is
//!     the high speed, taken when the selection goes from none to some. Bit 0
//!     of `020Eh` exchanges drives 0 and 1 with 2 and 3. The console has drive
//!     0. The other ports read `FFh`, `single-source (Geartowns)`. The enable
//!     hides a request but does not lose it, `single-source (FMT)`. A DMA
//!     cycle carries one byte, also as a word, and none without a request,
//!     `single-source (Geartowns)`.
//! 77. **Floppy drive.** It is ready with a disk 363 ms after the motor starts,
//!     and 480 ms after the disk goes in with the motor on,
//!     `single-source (Geartowns)`; a console took 430 to 530 ms. There the
//!     second time only starts when software reads `0208h`; here it always
//!     starts with the disk, `choice`. While the drive is ready the index hole
//!     shows for 2.9% of each turn. The turn has 360 rpm for a 2HD disk or the
//!     high speed, otherwise 300 rpm. The disk change is set without a disk,
//!     and after a new one until the head steps. An empty drive reports a
//!     protected disk. The head goes from cylinder 0 to 82.
//!     `single-source (Geartowns)`. The place of the disk in its turn follows
//!     the time since power-on, and a reset leaves the head where it is,
//!     `choice`. Without a turning disk no index comes, so a transfer that was
//!     under way stays busy until a forced end or a new disk, `inferred` from
//!     the controller; Geartowns ends its search.
//! 78. **Floppy head.** The head reads 55 ms after the controller loads it,
//!     `single-source (Geartowns)`. The controller model keeps it loaded until
//!     a command lifts it, where a console lifts it by itself after 15 turns
//!     without a command.
//! 79. **Floppy disks.** The formats of the console are 2DD, 80 cylinders of 8
//!     sectors with 512 bytes at 300 rpm, and 2HD, 77 cylinders of 8 sectors
//!     with 1024 bytes at 360 rpm, `official` \[1, section 9.2]. A 2DD disk
//!     needs the 1 MHz clock without the high speed, and a 2HD disk the 2 MHz
//!     clock. At another setting the head finds no sector. The drive turns
//!     every 2HD disk at 360 rpm, so it finds none on the image of
//!     a 1.44 MB disk.
//!     `single-source (Geartowns)`. The crate `top-floppy` has the image
//!     formats and the layout of a track.
//! 80. **Floppy writes.** They stay beside the image, which never changes. A
//!     format needs the clock of the disk, else the track is left without a
//!     format. A 1.44 MB disk that the console formats turns at 360 rpm, so
//!     the drive then reads it. `single-source (Geartowns)`, which from the
//!     first formatted track on also reads the other tracks of such a disk;
//!     here only the formatted ones, `choice`.
//! 81. **IC card slot.** The window at `D00000h` shows 1 MiB of a card of up to
//!     64 MiB; port `0490h` has the bank in bits 0 to 5. Port `0491h` bit 0
//!     shows the attribute memory instead. Port `048Ah` has a change flag in
//!     bit 7, which a read clears, and in bits 2 and 1 the card detect lines,
//!     high without a card. The window reads ones and takes no write without a
//!     card, past its end and in the attribute memory. The battery and ready
//!     bits are zero (U-4753). `consensus` \[3]\[4]. Without a card the
//!     protection bit reads one, `single-source (FMT)`. A processor reset does
//!     not reach the slot. A reset of the board clears the bank and the
//!     attribute bit but keeps the change flag. The size of a card is a
//!     multiple of 1 KiB. `single-source (Geartowns)`.
//! 82. **Pad ports.** Ports `04D0h` and `04D2h` read the data lines in bits 0
//!     to 3 (up, down, left, right), the trigger lines in bits 4 and 5 (A, B)
//!     and the common line in bit 6. A held button of the data and trigger
//!     lines pulls its line to zero; Run is left and right together, Select is
//!     up and down. The outputs at `04D6h` drive the trigger and common lines,
//!     and a line that they hold at zero reads zero. `official` \[1, section 10]. Bit 7 is zero, an
//!     empty port returns the outputs, and `04D6h` reads ones,
//!     `consensus` \[3]\[4]. A reset of the board sets the trigger outputs and
//!     clears the common lines, `single-source (Geartowns)`; the FPGA core
//!     clears both.
//! 83. **Pads.** The pad of the console holds the common line at zero, and
//!     Zoom lets it go: bit 6 reads one only while Zoom is held and the output
//!     is one (U-4715). A six-button pad puts Z, Y, X and C on the data lines
//!     while the common line is one. `consensus` \[3]\[4]. With it bit 7 reads
//!     one, and A and B do not depend on the trigger outputs,
//!     `single-source (Geartowns)` (U-4754).
//! 84. **Mouse.** Each edge of the common line puts the next four bits of a
//!     report on the data lines: X high, X low, Y high, Y low. The counts are
//!     signed, right and down negative, and a pause of more than 150 µs starts
//!     a new report, `official` \[1, section 10]. The buttons are on the
//!     trigger lines, and a report takes the movement at its first edge,
//!     `consensus` \[3]\[4]. The 150 µs are for the third edge; the others
//!     allow 1 ms. A report has at most 127 counts each way, and what is over
//!     goes into later reports. The lines change at once. A reset of the board
//!     clears the movement. `single-source (Geartowns)` (U-4755).
//! 85. **Keyboard line** \[1, section 10]. `0600h` gives the byte in the
//!     buffer and empties it, `0602h` bit 0 says that there is one, and an
//!     empty buffer reads zero, `consensus` \[3]\[4]. A byte takes eleven bits
//!     at 9600 bit/s: speed and parity are `official`, one stop bit is
//!     `inferred`. The keyboard waits for the buffer to be empty, `inferred`.
//!     `0604h` bit 0 enables interrupt 1 and reads as its cause, `consensus`;
//!     it does so also while the interrupt is off, `single-source (Geartowns)`
//!     (U-4756).
//! 86. **Keyboard reset.** `A0h` on port `0602h` is answered with `B0h`,
//!     `7Fh`, `E8h`, `25h`, `A1h` with the first two or with all four, and
//!     both turn the interrupt off. `A1h` and `A2h` on port `0600h` are
//!     answered with the four bytes and keep the interrupt. The answers are
//!     `consensus` \[3]\[4]; that `A1h` is long only right after `A0h`, and
//!     that `0602h` turns the interrupt off, is `single-source (Geartowns)`.
//!     Without a keyboard nothing arrives, `choice` (U-4757).
//! 87. **Keys.** A key sends its flags, then its code. The flags are `A0h` for
//!     a press, `B0h` for a release and `F0h` for a repeat, plus `08h` while
//!     Control and `04h` while Shift is held after the event. The last key
//!     pressed repeats until its release, first after 400 ms and then every
//!     30 ms. Commands `A9h` to `ABh` make the delay 400, 500 or 300 ms, `ACh`
//!     to `AEh` the time between repeats 50, 30 or 20 ms, and a reset on port
//!     `0602h` goes back to the first values. Flags, times and the codes are
//!     `consensus` \[3]\[4]. The FPGA core lacks 16 of the 117 keys, `=` and
//!     `000` of the number pad and PF13 to PF20 among them, and a second `A1h`
//!     in a row changes no time there: both `single-source (Geartowns)`.
//!     Control, Shift and Alt do not repeat, a reset on port `0602h` ends the
//!     repeat, and a press or a repeat needs room for the release of each key
//!     held, `single-source (Geartowns)`. The keys held follow the answer to a
//!     reset as far as there is that room, `choice` (U-4758).
//! 88. **No serial port.** The computers have one at `0A00h` to `0A0Bh`, with
//!     interrupt 2. The console has none, `consensus` \[3]\[4], so interrupt 2
//!     stays low. The ports read `FFh` and writes do nothing,
//!     `single-source (Geartowns)` (U-4759).
//! 89. **Firmware by digest.** The parts of the firmware are recognised by
//!     their SHA-1 alone, never by name or size, in either byte order. In a
//!     2 MiB mask ROM one known part fixes which ROM it is and its byte order.
//!     The 20-dot font has no digest of its own in the console's lists and
//!     counts only in a mask ROM whose whole digest is listed. A part with
//!     another digest is named and not used. The digests are
//!     `single-source (MAME)` \[5]; a second list confirms some of the console's
//!     \[1, section 11]. The rules are a `choice` (U-4716).
//! 90. **Clock chip.** A write to port `0070h` puts bits 3-0 on the data
//!     lines, and port `0080h` drives the pins: bit 7 both chip selects, bit 2
//!     READ, bit 1 WRITE, bit 0 ADDRESS WRITE. Port `0070h` reads the data in
//!     bits 3-0 and, in bit 7, the `BUSY` pin: 1 while the clock is ready.
//!     `consensus` \[2]\[3]\[4]\[5]. Bits 6-4 read zero, `consensus`
//!     \[3]\[4]\[5], and bit 7 needs no chip select, `consensus` \[3]\[4]. The data bits read zero while the chip
//!     drives nothing, `single-source (Geartowns)` (U-4760). Port `0080h`
//!     reads `FFh`, `consensus` \[3]\[4]. That STOP is tied low, and that a
//!     board reset clears the two latches and not the time, is `inferred`.
//!     Where the clock stands in a second at power-on is not known: here tick 0
//!     is the beginning of one, `choice`.
//! 91. **Two fixed ports.** Port `0400h`, the resolution, reads `FEh`,
//!     `consensus` \[3]\[4]. The FM-R register at `CFFA0h`, also port `FFA0h`,
//!     reads zero, `single-source (Geartowns)`.
//! 92. **Main memory** has rows of 1 KiB, and one of them is open. A cycle right
//!     behind the one before it has no wait in the open row. In another row a
//!     read waits 1.75 clocks, or 0.75 behind a write, and a write 3.25. After
//!     an idle clock or a DMA unit a read waits two clocks and a write none.
//!     Cycles elsewhere leave the row open. Together with quirk 93 this puts
//!     eight loops inside the times measured on a console \[2]. The form of the
//!     rules and the numbers are `inferred` from them (U-4761).
//! 93. **Refresh.** Every 15.6 µs main memory refreshes for 10 clocks and closes
//!     the row. A cycle at main memory waits for the end; others go on.
//!     `inferred`, as in quirk 92.
//! 94. **Waits elsewhere**, in clocks for a read and a write. Linear video
//!     memory and sprite memory: 4.5 and 3.39. FM-R windows: 7.21 and 5.57 for
//!     a byte, 11.22 and 9.65 for a word. FM-R registers: 6 and 4. Settings
//!     memory: 6.16 and 4. Wave memory: 55.85 and 54.75. ROM, the card and
//!     places without an owner: 5.69. A read that starts right behind another,
//!     at the address where that one ended, waits 1.79 clocks less in video
//!     memory and 1.75 less in ROM, for bytes and words. The numbers are `single-source (Geartowns)`, except the reads of video memory
//!     and ROM, which are fitted here to the loops of \[2] (U-4761).
//! 95. **Port waits.** 6.44 clocks for a read and 5.11 for a write, 4.17 at a
//!     port without an owner. The CD controller, the FM chip, the palette and
//!     output control are slower, and the settings memory is faster.
//!     `single-source (Geartowns)` (U-4761). The two acknowledge cycles of an
//!     interrupt take 2 µs together, `single-source (Geartowns)`.
//! 96. **DMA pace.** A unit takes 1917 ns, a byte or a word and with any
//!     device, so 2 KiB in bytes take 3.93 ms, also while the processor uses
//!     the bus \[2]. `single-source (FMT)`. The controller gives the bus back for
//!     the last sixth of a single transfer and keeps it between the units of
//!     the other modes, and a unit that came late does not move the next one,
//!     `single-source (Geartowns)`. The processor gets one cycle before the
//!     controller takes the bus again, `choice` (U-4762). A request that does
//!     not end in cascade mode, or in demand mode with automatic start, keeps
//!     the processor off the bus for ever, `inferred`.
//!
//! 97. **Main memory card.** The standard board has 2 MiB. Both references
//!     offer 4 MiB total \[6]\[7]. This is evidence for an optional configuration,
//!     with the origin of the card still open (U-4711). The processor and DMA
//!     see the same additional bytes, with no wrap at 2 MiB. The usual RAM
//!     waits apply to the extra rows, `inferred` (U-4764). Only the card
//!     answers the size port, `single-source (Geartowns)` \[6].
//!
//!     | Address or port | Standard | With card |
//!     |---|---|---|
//!     | `200000h`–`3FFFFFh` | open | main RAM, read/write |
//!     | `400000h`–`5FFFFFh` | open | open |
//!     | IN `05E8h` | `FFh` | `04h` (total MiB) |
//!     | OUT `05E8h` | ignored | ignored |
//!
//! 98. **Car Marty.** The car unit has 2 MiB and no internal floppy
//!     (\[8], \[1] §1, `single-source`). Its split ROM set shares the OS,
//!     dictionary and font with the console. The system, all four extension
//!     parts and optional serial ID differ (\[8], `single-source`). Until
//!     measured, use the common address lines and identification ports
//!     (\[8], `inferred`). The board ID in a launch is independent of the
//!     guest's processor and model bytes. U-4765 covers these choices.
//!
//!     | Address or port | Car Marty |
//!     |---|---|
//!     | `200000h`–`5FFFFFh`, IN `05E8h` | open, no RAM card fitted |
//!     | `680000h`–`87FFFFh` | Car extensions 0 to 3, 512 KiB each |
//!     | `FC0000h`–`FFFFFFh`, boot alias at `F8000h` | Car system ROM |
//!     | `0030h`–`0032h` | quirks 14 and 15 with the car serial ROM |
//!     | `0200h`–`020Eh` | open, writes ignored, IRQ 6 and DREQ 0 idle |
//!
//! # Known unknowns
//!
//! - U-4701: which of two sprites covers the other.
//! - U-4702: the first two lines of the sprite half.
//! - U-4703: which side of a floppy disk the side bit selects.
//! - U-4704: 24 and 31 kHz modes in the television field.
//! - U-4705: exact dot clocks.
//! - U-4706: the PCM chip marked RU6101MF.
//! - U-4707: levels of the sound sources.
//! - U-4710: high byte of a DMA address.
//! - U-4708: seek, spin-up and rotation of the CD drive.
//! - U-4709: purpose of CD commands `81h`, `86h`, `1Fh` and `9Fh`.
//! - U-4711: memory expansion.
//! - U-4764: card address lines, waits and size reporting on hardware.
//! - U-4712: mirrors of the video memory views.
//! - U-4713: ports `0487h`, `0488h`, `0494h` and `0496h`.
//! - U-4714: extra hardware of the Car Marty.
//! - U-4765: Car Marty address lines, ID ports and drive interface.
//! - U-4716: which mask ROM digests belong to good dumps.
//! - U-4722: where the console shows the 20-dot font.
//! - U-4738: half brightness in output control.
//! - U-4739: a status read of the FM chip right after a data write.
//! - U-4740: control register of the electronic volume.
//! - U-4741: the converter's queue when it is full or empty.
//! - U-4742: bit 3 of sprite register 6.
//! - U-4743: what the FM-R display registers read.
//! - U-4744: the FM-R display page past the end of page 0.
//! - U-4745: port `05C8h` below bit 7, and which writes set it.
//! - U-4746: the font port at the end of the font and outside it, and its writes.
//! - U-4747: when a sprite entry is read and its pixels are drawn.
//! - U-4748: the low two bits of the number of a direct colour pattern.
//! - U-4749: which other accesses hold the sprite engine back.
//! - U-4750: when the CD drive gives subcode, and how its flags clear.
//! - U-4751: the readback of video registers through port `FDA4h`.
//! - U-4752: the de-emphasis of CD audio.
//! - U-4753: battery, ready and attribute memory of an IC card.
//! - U-4754: bit 7 and the trigger lines with a six-button pad.
//! - U-4755: pauses and delays of the mouse, and its largest movement.
//! - U-4756: how the bytes of the keyboard are paced.
//! - U-4757: answers to a keyboard reset, also without a keyboard.
//! - U-4758: a full queue, repeat of modifiers, keys held at a reset.
//! - U-4759: what the ports of the missing serial port read.
//! - U-4760: data bits of the clock chip while it drives nothing.
//! - U-4761: exact waits of memory and ports.
//! - U-4762: what the processor gets between two DMA units.
//! - U-4763: first contents of the battery-backed memories.
//!
//! # References
//!
//! 1. Project research, `docs/research/marty/README.md`.
//! 2. `fmtowns-tests`, commit `248c37a0`: `disc1-cpu-board/t12_memory.c`,
//!    `disc1-cpu-board/t16_protect.c`, `disc5-pass-fail/c16_protect.c`,
//!    `disc5-pass-fail/c313_irq.c`,
//!    `disc2-video/t21_sync.c`, `disc2-video/t24_crtc.c`,
//!    `disc5-pass-fail/c24_crtc.c`, `disc5-pass-fail/c21_sync.c`, `disc1-cpu-board/t13_bus.c`,
//!    `disc1-cpu-board/t11_census.c`,
//!    `disc1-cpu-board/t15_rtc.c`,
//!    `disc1-cpu-board/t14_timer2.c`, `disc5-pass-fail/c14_timer2.c`,
//!    `disc5-pass-fail/c23_irq.c`, `disc5-pass-fail/c44_drive.c`,
//!    `disc5-pass-fail/c310_errors.c`, `disc5-pass-fail/c312_play.c`,
//!    `disc3-sound-cd/t312_play.c`, `disc3-sound-cd/t35_stop.c`,
//!    `disc5-pass-fail/c35_stop.c`, `disc3-sound-cd/t38_timing.c`,
//!    `disc3-sound-cd/t36_pregap.c`, `disc3-sound-cd/t33_ym.c`,
//!    `disc3-sound-cd/t313_irq.c`, `disc2-video/t29_sprite.c`,
//!    `disc2-video/t210_regs.c`, `disc5-pass-fail/c29_sprite.c`,
//!    `disc5-pass-fail/c210_regs.c`, `disc4-input-storage/t44_drive.c`,
//!    `disc4-input-storage/t43_keyboard.c`,
//!    `disc4-input-storage/t49_card.c`, `disc5-pass-fail/c49_card.c`,
//!    `disc5-pass-fail/c13_bus.c`, `disc5-pass-fail/c39_transfer.c`.
//! 3. Geartowns, commit `c2fcd462`: `system/memory.cpp`,
//!    `system/machine_profiles.h`, `system/system_control.cpp`,
//!    `system/io.cpp`, `system/pit.cpp`, `system/pic.cpp`,
//!    `system/upd71071.cpp`, `system/upd71071.h`, `i386/i386_bus.cpp`,
//!    `system/msm58321.cpp`, `cdrom/cdrom.cpp`,
//!    `cdrom/cdrom_audio.cpp`, `video/video.cpp`, `video/sprite.cpp`,
//!    `audio/ym3438.cpp`, `audio/rf5c68.cpp`, `audio/audio.cpp`,
//!    `audio/audio_inline.h`, `drive/fdc.cpp`, `drive/fdc.h`,
//!    `drive/fdc_inline.h`, `drive/mb8877.h`,
//!    `drive/mb8877.cpp`, `drive/memory_card.cpp`,
//!    `input/input.cpp`, `input/input.h`, `input/keyboard.cpp`,
//!    `input/keyboard.h`.
//! 4. `Marty_MiSTer`, commit `06075787`: `rtl/mainboard/towns_memmap.sv`,
//!    `rtl/mainboard/marty_mainboard.sv`, `rtl/cdrom/towns_cdc.sv`,
//!    `rtl/cdrom/cd_sub_mpu.sv`, `rtl/gatearray/towns_crtc.sv`,
//!    `rtl/gatearray/towns_audio_mixer.sv`, `rtl/chips/rf5c68/rf5c68.sv`,
//!    `rtl/mainboard/towns_intctrl.sv`, `rtl/gatearray/towns_sprite.sv`,
//!    `rtl/gatearray/towns_vram_ctrl.sv`,
//!    `rtl/mainboard/towns_iccard.sv`,
//!    `rtl/mainboard/towns_padport.sv`, `rtl/mainboard/towns_keyboard.sv`,
//!    `rtl/mainboard/towns_rs232.sv`.
//! 5. MAME, commit `938df4c2`: `fujitsu/fmtowns.cpp`, console memory map,
//!    clock chip ports and firmware digests.
//! 6. Geartowns, commit `c2fcd462`, `src/system/machine_profiles.h:42,56-58,133`,
//!    `src/geartowns_core.cpp:2861-2862`, `src/system/system_control.cpp:165-170,333-335`.
//! 7. MAME, commit `938df4c2`, `src/mame/fujitsu/fmtowns.cpp:2854-2870`.
//! 8. MAME, commit `938df4c2`, `src/mame/fujitsu/fmtowns.cpp:63,2030-2052,2986-2998,3012`.
//!
//! The sources were read for behaviour; no code is taken from them.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::match_same_arms,
    clippy::struct_excessive_bools,
    reason = "address and register fields are fixed bit patterns"
)]

extern crate alloc;

pub use enhance::{CdSpeed, CpuClock, Enhancements};

/// Tag of the machine in a state file (ADR-0055, section 3).
pub const MACHINE_TAG: [u8; 4] = *b"MRTY";

/// Board fitted at launch (quirk 98). The ID is independent of the ROM bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Model {
    /// Marty, Marty 2 and TC Marty.
    #[default]
    Console,
    /// Car Marty without the internal drive.
    Car,
}

impl Model {
    /// Stable model ID for launch options and console storage.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Console => "console",
            Self::Car => "car",
        }
    }

    #[must_use]
    pub const fn has_floppy(self) -> bool {
        matches!(self, Self::Console)
    }
}

pub mod bus;
pub mod card;
pub mod cd;
pub mod clock;
pub mod dma;
pub mod enhance;
pub mod firmware;
pub mod floppy;
pub mod fm;
pub mod glyph;
pub mod interrupt;
pub mod keyboard;
pub mod map;
pub mod memory;
pub mod mixer;
pub mod pad;
pub mod pcm;
pub mod port;
pub mod rtc;
pub mod sound;
pub mod sprite;
pub mod system;
pub mod timers;
pub mod video;
