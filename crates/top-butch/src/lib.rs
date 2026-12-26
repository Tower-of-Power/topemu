//! # Atari Jaguar CD — Butch 1 / Butch 2
//!
//! ## Used in
//!
//! The top-loading Jaguar CD unit plugs into the console's cartridge port and
//! provides its own pass-through port. The Atari development manual pairs
//! Butch 1 with CD BIOS 2.x and Butch 2 with CD BIOS 2.x or 4.x. The older
//! Butch 1 units were development hardware. (**official** \[1]\[2])
//!
//! ## Overview
//!
//! Butch bridges the Jaguar bus to a Philips CD mechanism, with separate
//! paths for DSA commands and replies, a serial sample stream, subcode and
//! the unit's own EEPROM. The mechanism's 83C654 microcontroller controls
//! the motor, focus, seeks and TOC acquisition through the servo and SAA7345
//! decoder. Jaguar software can observe the mechanism through its pins and
//! protocol. The 8051-family program and internal registers have no guest
//! address space. Model its externally observable state and events.
//! (**official** \[1]\[2], **single-source (MAME)** for part identification \[6])
//!
//! The board supplies Jaguar ECPUCLK to the host interface. The mechanism has
//! a 12 MHz MCU crystal and a 33.8688 MHz decoder crystal. The drive provides
//! the serial bit and word clocks on the external path. A frame holds 2,352
//! bytes (588 pairs of 16-bit words) and takes 1/75 s at 1× or 1/150 s at 2×.
//! That is 176,400 or 352,800 bytes/s. Schedule drive events in emulated time.
//! (**official** \[1]\[2])
//!
//! ## Register / port map
//!
//! Addresses are byte addresses in the Jaguar's big-endian bus. The common
//! register map occupies the bottom of the expansion I/O window. DSA data
//! uses the low word of the longword at `$DFFF08`. Exact alias bounds and
//! unused lanes are U-2860. (**consensus** for the listed addresses \[4]\[6]\[7])
//!
//! ```text
//! Address   Access  Register  Guest-visible fields (longword bit numbers)
//! DFFF00    R/W     BUTCH     W 0 master IRQ, 1 FIFO half, 2 frame, 3 time match,
//!                               4 TX empty, 5 RX full, 6 CIRC error enable
//!                             R 9 FIFO half, 10 frame, 11 subcode, 12 TX empty,
//!                               13 RX full, 14 uncorrectable error
//!                             High word 17 drive reset, 18 CD ROM selection,
//!                               19 lid reset, 20 cartridge removal reset (see 8)
//! DFFF04    R/W     DSCNTRL   W 16 DSA enable; read participates in DSA service
//! DFFF0A    R/W     DS_DATA   W command word; R receive word
//! DFFF10    R/W     I2CNTRL   0 drive serial input, 1 route to Jerry, 2 FIFO feed,
//!                               3 selects 16-bit access, 4 FIFO nonempty (R)
//! DFFF14    R/W     SBCNTRL   Subcode capture control and interrupt acknowledge
//! DFFF18    R       SUBDATA   Subcode latch A; low word carries Q byte and tag
//! DFFF1C    R       SUBDATB   Subcode latch B (other channels)
//! DFFF20    R/W     SB_TIME   Subcode time compare, enable at bit 24
//! DFFF24    R       FIFO      Read stream data
//! DFFF28    R       I2SDAT2   Second FIFO address, same stream
//! DFFF2C    R/W     CD EEPROM W 0 select control, 1 clock, 2 DI; R 3 DO/busy
//! ```
//!
//! Low BUTCH enable and status assignments follow Virtual Jaguar and the
//! FPGA model where they agree. MAME places the enable byte in bits 16–22
//! and the Atari manual differs on some frame, match and DSA enable bits.
//! Treat the map above as the BIOS-facing baseline, with subcode/error
//! assignments and high-word reset behavior tracked in U-2860 and U-2862.
//! (**single-source (Virtual Jaguar)** for the BIOS-facing choice \[1]\[4]\[6]\[7])
//!
//! ## Behaviour and quirks
//!
//! 1. **Register side effects and ordering.** Read BUTCH as the low enable
//!    bits combined with live status by bitwise OR. Only the enable bits are stored on a
//!    low-word write. The BIOS does read/modify/write to service/rearm
//!    Butch, so a held cause may produce a fresh service edge after the
//!    write. Status bits are read-only. Consume a DSA receive word via
//!    `DS_DATA` and drain FIFO data via the FIFO ports. A DSCNTRL read
//!    acknowledges the DSA latch. It must leave an unread reply available
//!    to the handler, which may read DSCNTRL before inspecting RX-full.
//!    Present subsequent words at their own serial turnaround. Treat an
//!    early dummy read as a read of the previous receive latch. I2CNTRL
//!    bit 4 is also live status and must clear when the FIFO is drained.
//!    (**single-source (Virtual Jaguar)** for service ordering and dummy
//!    reads \[4], **consensus** for live FIFO status \[4]\[7])
//!
//! 2. **Mechanism command transactions.** DSA uses data, strobe and
//!    acknowledge signals, independently of the I²S clock. The command
//!    byte is the high byte of the 16-bit `DS_DATA` word and its operand is
//!    the low byte. Firmware polls TX-empty to pace writes and RX-full
//!    to receive replies. A command and each reply have a turnaround even
//!    when the main IRQ is masked. Retain the order of outstanding replies
//!    when commands are written back to back. Virtual Jaguar's fixed
//!    queue length and half-scanline scheduler are approximations, and
//!    exact busy/ready timing remains U-2861.
//!    (**official** for the wiring and Philips family transport \[2]\[3],
//!    **single-source (Virtual Jaguar)** for the scheduling baseline \[4])
//!
//!    ```text
//!    Word   Operation and response used by the BIOS-facing reference
//!    01tt   Seek to the start of track tt and play. Found reply 01tt.
//!    0200   Stop stream. Stopped reply 0200.
//!    03ss   Short TOC for session ss. Five tagged words and 0400.
//!    0400   Pause. 0400 on success.
//!    0500   Resume. 0400 on success.
//!    10mm   Set seek minutes. TX handshake only.
//!    11ss   Set seek seconds. TX handshake only.
//!    12ff   Set seek frame and start seek. Found 0100 on completion.
//!    14ss   Long TOC for session ss. Five tagged words per track.
//!    15mm   Set mode/speed. 17mm mode status.
//!    18ss   Spin up for session ss. 0143 in the reference.
//!    5000   Disc status. 03nn, with nn set to the session count in Virtual Jaguar.
//!    51vv   Audio volume. 00 mutes, FF restores full scale. Philips reply 51vv.
//!    5400   Number of sessions. 54nn.
//!    70nn   Set DAC/serial format. 70nn echo. BIOS uses 7001 for non-oversampled audio.
//!    ```
//!
//!    **Consensus** on play/stop, TOC and mode/DAC tags where Virtual Jaguar
//!    and MAME agree \[4]\[6]. **Official (Philips family)** for volume,
//!    error and status definitions \[3]. The BIOS-facing pause/resume
//!    success reply follows Virtual Jaguar. MiSTer returns `$0141`/`$0142`.
//!    `$0400` is status with error byte zero and can terminate a reply
//!    sequence. Nonzero error bytes include `$02` for focus/no disc and
//!    `$08` for an unavailable TOC. Philips defines `$50` as a status-bit
//!    query, and MiSTer models it separately from `$54`. Do not infer the
//!    Jaguar lid/change bits from Virtual Jaguar's session-count stand-in
//!    (U-2861, U-2863). (**single-source (Virtual Jaguar)** for the Jaguar
//!    reply choices and game traces \[4], divergences \[3]\[7])
//!
//! 3. **Session TOC and seek.** Sessions are zero-based in `$03ss` and
//!    `$14ss`. Track numbers are disc-wide and one-based. The short TOC
//!    returns tags `$20` first track, `$21` last track, and `$22/$23/$24`
//!    absolute lead-out MSF. Long TOC uses `$60` track, `$61` control/address
//!    in the Philips documentation, and `$62/$63/$64` absolute start MSF.
//!    Virtual Jaguar and MAME repeat the track number in `$61`. Preserve
//!    actual control/address in the media model and use the reference
//!    payload for the initial Jaguar baseline. Virtual Jaguar drops RX-full
//!    after the last long-TOC track, with `$0400` on a further read. MAME
//!    queues `$0400` as a final word and MiSTer uses `$65ss`. The real wire
//!    termination and `$61` payload need confirmation (U-2861).
//!    (**consensus** for the basic tags \[4]\[6], **official (Philips family)**
//!    for the `$61` field \[3], divergences \[4]\[6]\[7])
//!
//!    DSA MSF operands are binary bytes. For a media API whose LBA 0 equals
//!    absolute 00:02:00, use LBA = (minutes × 60 + seconds) × 75 + frames −
//!    150, keeping addresses signed where real pregap data exists. The
//!    address convention is independent of drive speed. Start the seek only
//!    on the frame command. During cold boot the BIOS can issue STOP while
//!    waiting for Found. STOP stops playback and preserves pending seek
//!    completion and already buffered data. An already-streaming seek to
//!    the current frame still answers Found without rewinding the stream.
//!    A real drive need not land exactly at the start of the requested
//!    frame. The BIOS uses markers to align the resulting stream.
//!    (**official** for imperfect landing and MSF frame rate \[1]\[3],
//!    **single-source (Virtual Jaguar)** for the command ordering \[4]\[5])
//!
//! 4. **Mode and cadence.** In `$15mm`, operand bits 2–0 encode `001`
//!    for 1× and `010` for 2×. Bit 3 is clear for audio and set for data.
//!    Thus `$1501/$1502` select audio and `$1509/$150A` select data. The
//!    matching replies are `$1701/$1702/$1709/$170A`. Keep the complete
//!    operand in the reply for BIOS commands. The BIOS can retry a read
//!    by selecting 1× then 2× before issuing another seek. The 32-byte
//!    half-full batch takes about 181.4 µs at 1× and 90.7 µs at 2×.
//!    Philips documents `$1500` as a current-mode query and bits 5–4
//!    as reporting options and bit 6 as pause-at-track-end. Virtual Jaguar
//!    echoes all operands, ignores unsupported speed codes, and starts
//!    at 2×, where the Philips family manual specifies a 1× audio default.
//!    Jaguar reset defaults and non-BIOS operands are U-2861.
//!    (**official** for rates, retry and Philips encodings \[1]\[3],
//!    **consensus** for the mode reply tag and echo \[4]\[6])
//!
//! 5. **FIFO and GPU interrupt.** The working FIFO model is 16 entries of
//!    32 bits with half-full at eight entries and nonempty at one. Both
//!    ports drain one ordered stream. A longword read takes one entry and
//!    exposes the earlier serial word in its upper half. The BIOS stream
//!    ISR sometimes reads a ninth longword. Underflow behavior and byte/
//!    halfword consumption are U-2860. Virtual Jaguar's continuous
//!    over-read and one-word post-seek FIFO phase adjustment are
//!    approximations to compare with hardware. Keep the FIFO gate
//!    (I2CNTRL bit 2) independent of the Jerry route (bit 1).
//!    (**single-source (MiSTer)** for depth \[7], **single-source (Virtual
//!    Jaguar)** for firmware observations and approximations \[4])
//!
//!    Atari describes CD interrupt redirection through Jerry. The BIOS's
//!    GPU handler runs on IRQ1 (Jerry/DSP vector `$F03010`). Butch's
//!    enabled FIFO/DSA events latch Jerry external interrupt status. Route
//!    the GPU event through that path, with the GPU enable and acknowledge
//!    serviced separately from the source latch. Virtual Jaguar gates
//!    68000 level 2 delivery on both Jerry external interrupt enable and
//!    Tom's DSP/Jerry interrupt mask. BIOS data transfer typically leaves
//!    the 68000 delivery gated and its GPU ISR services the source. It reads
//!    DSA first when pending, then enables FIFO feed after seek completion.
//!    With a `CD_init` GPU handler installed, any other source enabled in
//!    JINTCTRL may be mistaken for CD. The manual allows about 54 µs of
//!    service latency at 2× after interrupt overhead. (**official** for
//!    routing and latency \[1], **single-source (Virtual Jaguar)** for
//!    vector, gates and rearming order \[4])
//!
//! 6. **Optional DSP and audio paths.** `CD_jeri` selects the Butch-to-Jerry
//!    serial route without a GPU FIFO copy into DRAM. For the documented
//!    DSP handler, set SMODE at `$F1A154` to `$14`. Jerry receives the
//!    drive's bit and word clocks in this mode. Its serial sample IRQ
//!    goes to DSP SSI (IRQ1, vector `$F1B010`), independent of GPU IRQ1.
//!    A guest DSP handler can read LRXD/RRXD and copy to DRAM or write
//!    LTXD/RTXD for audio. For Red Book audio Atari documents a just-seek
//!    followed by `CD_ack` with this serial route and a sample-forwarding
//!    handler. Normal CD-DA feeds 44.1 kHz stereo. When the firmware
//!    restores SMODE `$15`, Jerry supplies the internal bit clock
//!    `system clock / (2 × (SCLK + 1))`. The reference models external
//!    SSI at 44.1 kHz in both modes. ADR-0035 uses 588 pairs per data sector
//!    at 75 or 150 sectors/s, with CD-DA fixed at 44.1 kHz. A powered
//!    mechanism keeps clocking zero words at 44.1 kHz when paused, stopped,
//!    seeking or empty. The idle signal feeds slave Jerry through the serial
//!    route and leaves the FIFO and sector status alone. Hardware timing
//!    when entering or leaving idle or switching clocks remains U-2867.
//!    (**official** \[1]\[2]\[8], **single-source (Virtual Jaguar)** for
//!    the external SSI cadence and idle behavior \[4])
//!
//! 7. **Data within audio tracks.** Jaguar game data uses the raw audio
//!    sector stream. The TOC and 2,352-byte frames do not contain a
//!    filesystem or a Mode 1 user-data field. The serial link shifts
//!    each 16-bit sample most-significant bit first. For little-endian
//!    raw samples, swap the byte pair as it reaches the big-endian guest.
//!    A raw pair `22 11 44 33` gives guest words `$1122, $3344` in that
//!    order. Each 32-bit FIFO entry holds a right word and the left word
//!    after it, so the first entry after a seek starts at byte 2 of the
//!    sector. Discs are mastered for this: their markers sit at byte offsets
//!    that leave remainder 2 when divided by 4 (observed on two retail
//!    discs, consensus with \[4]). Keep sector byte-order normalization at the image boundary so
//!    that the media model supplies equivalent BIN bytes. Convert those
//!    bytes to Jaguar word order once at the Butch consumer boundary, as
//!    specified by S-JAG-MEDIA and ADR-0035. Atari defines a partition
//!    marker as 16 identical 32-bit words (64 bytes). The BIOS searches
//!    the stream for the marker before
//!    delivering the payload. Atari track framing uses `ATRI` repetitions
//!    and identifying header/tailer strings. The boot track is the first
//!    track of session 1 (the second session), and carries a big-endian
//!    destination address and byte count after the header. Firmware reads
//!    up to 64 KiB of startup code and transfers 68000 control to it.
//!    (**official** for layout, markers and boot fields \[1],
//!    **single-source (Virtual Jaguar)** for pair and FIFO ordering \[4]\[5])
//!
//! 8. **Reset, selection and media change.** The board routes the console
//!    reset, a distinct mechanism reset and a mechanical lid switch.
//!    The working board model treats BUTCH bits 17–20 as drive reset,
//!    expansion ROM select, lid reset and cartridge-pull reset controls.
//!    MiSTer uses bit 18 to select the CD ROM over pass-through space.
//!    Virtual Jaguar stages the ROM directly and uses bit 18 for a FIFO
//!    alias during BIOS reads. The authoritative decode/transition edges
//!    need a board trace (U-2860, U-2863). A console reset restarts both
//!    guest firmware paths and clears volatile drive state: pending DSA
//!    words, seek/play state, FIFO, subcode and IRQ state. Keep mounted
//!    media and persistent saves across a soft reset. Treat lid opening,
//!    lid closing empty, and closing with media as separate inputs. Invalidate
//!    the old TOC and buffered stream on removal, stop delivery from the
//!    old medium and make the replacement TOC available only after the new
//!    disc is ready. Atari's `CD_switch` in BIOS 4.0+ waits for lid open and
//!    close with a readable disc, rebuilds the TOC at `$2C00`, and returns
//!    without resetting the system. Virtual Jaguar models a frontend eject
//!    flag and reloads the system on close. That reload is outside the
//!    hardware contract. (**official** for the wiring and `CD_switch` \[1]\[2],
//!    **single-source (Virtual Jaguar)** for the reset baseline \[4]\[5],
//!    selector divergence \[4]\[7])
//!
//! 9. **Cold boot and firmware ownership.** The console boot ROM provides
//!    the 68000 reset vectors and initializes Tom and Jerry. Its normal
//!    mapped base is `$E00000`. The CD expansion ROM is a separate board
//!    image at the cartridge-window base `$800000` (logical window
//!    `$800000–$83FFFF` in MAME). The console's K/M firmware labels refer
//!    to the former. Retail/developer CD firmware refers to the latter.
//!    For retail cold boot use the console ROM and the matching retail CD
//!    expansion ROM. The retail CD BIOS executes its own disc authentication
//!    and only hands off after accepting the disc. It reads the disc's
//!    mastered compatibility information through the normal stream. Real
//!    pregap contents can matter to this path, so preserve recorded audio
//!    words and session positions there, including pregap bytes that are
//!    absent in an image reconstructed from TOCs or cooked sectors. After
//!    authentication the BIOS builds the TOC at `$2C00` and loads and enters
//!    the boot track through the guest, as in note 7. A normal music disc
//!    can enter the BIOS player. (**official** for handoff and layout
//!    \[1]\[2]\[8], **consensus** for cart-window mapping \[5]\[6],
//!    **single-source (`BigPEmu`)** for material pregap data, corroborated
//!    as a media-preservation requirement in Virtual Jaguar \[5]\[14])
//!
//!    For Atari's development setup the development tool loads the CD
//!    routines into DRAM on the development console. Use the firmware and
//!    board revision combinations in Used in. A developer expansion ROM
//!    image is a separate selection. The catalogued developer image has
//!    erased startup fields at `$800000` and `$800400–$80040B`. Series K
//!    cannot take the retail header path to `$802000` with that image.
//!    Atari documents starting a related development program at that
//!    address under debugger control. A development launch tests the
//!    loader independently of stock reset. Physical pairings remain
//!    U-2864. (**single-source** for image observations \[16],
//!    **official** for controlled boot \[17])
//!
//!    Virtual Jaguar's options expose the two types of
//!    images independently, but in CD mode the CD setting takes precedence
//!    over the cartridge boot option. Its HLE entry-point traps, host boot
//!    parsing/copies and drive-speed overrides are outside the contract.
//!    Its BIOS option still has host-assisted authentication and handoff,
//!    so even its published BIOS-mode boots cannot qualify an unmodified
//!    cold boot. Boot and authentication stay with the guest instructions.
//!    (**official** for the development setup and Butch revisions \[1],
//!    **single-source (Virtual Jaguar)** for options and limitations \[5])
//!
//! 10. **CD-unit and cartridge EEPROMs.** The board EEPROM is a 93C46 in
//!     64 × 16 organization. It belongs to the unit and stays installed
//!     when discs or cartridges change. At `$DFFF2C`, bits 0/1/2 drive
//!     select, clock and DI respectively and bit 3 reads DO. Use MiSTer's
//!     active-low register-to-CS mapping as a starting point (MAME drives
//!     CS with bit 0 as written). The chip samples DI on rising SK while
//!     selected. A command is start bit 1, two opcode bits and six
//!     address bits, MSB first. Opcodes `10/01/11` read/write/erase a
//!     word. Opcode `00` uses the top two address bits `00/01/10/11`
//!     for EWDS/WRAL/ERAL/EWEN. Write and write-all carry 16 more bits.
//!     READ supplies a dummy zero then the word MSB first. Once a write
//!     or erase cycle starts, DO polls low while busy and high when ready
//!     after reselection. Program/erase enable defaults to off at power-on.
//!     The console BIOS can read factory-programmed words. Obtain a
//!     factory image separately from the user or a measured fixture.
//!     Preserve a configured image and its subsequent writes instead of
//!     restoring a fresh factory array on every reset. Polarity, timing
//!     and factory contents by board are U-2865.
//!     (**official** for part and chip protocol \[2]\[9], **single-source
//!     (MiSTer)** for CS inversion \[7], divergences \[4]\[6])
//!
//!     An ordinary cartridge's EEPROM belongs to the cartridge and is
//!     connected via the console's cartridge I/O wiring. Its control lines
//!     and persistence are specified by the Jaguar I/O and cartridge spec.
//!     It is independent of the CD EEPROM and of the Memory Track flash.
//!     A frontend may package the three stores together, but mounting a
//!     disc, resetting the mechanism or selecting one of the devices must
//!     never change ownership or contents of another device.
//!     (**official** for separate wiring \[2]\[8], **single-source
//!     (Virtual Jaguar)** for the packed frontend save layout \[5])
//!
//! 11. **Memory Track cartridge and real save routines.** The accessory
//!     plugs into the CD pass-through port. It has 128 KiB of 8-bit flash,
//!     with Atmel AT29C010 and AMD `Am29F010` command sets. The real flash
//!     probe uses the cartridge-space lane in the upper 16-bit word of
//!     each longword. Word writes carry command/data in the low byte of
//!     that word. Chip offset `n` maps to `$800000 + 4n` in the legacy
//!     physical-flash model (`$800000–$87FFFF`); the unlock writes are
//!     `$00AA` to `$815554` and `$0055` to `$80AAA8`. Follow with
//!     `$90` at the first unlock address to enter ID mode. Word reads
//!     at `$800000/$800004` return manufacturer/device `$1F/$D5` (Atmel)
//!     or `$01/$20` (AMD). Exit ID mode with `$F0` (after the same
//!     unlock prefix for Atmel). Board selection gives CD ROM reads and
//!     cartridge cycles their own ownership. The linear `$900000–$91FFFF`
//!     backing store and `$0055` readback at `$80AAA8` belong to the
//!     Romulator-compatible model used by current Virtual Jaguar/MiSTer.
//!     Use the physical flash command window for the stock cartridge.
//!     Physical overlay priority, width/lane effects and aliases remain
//!     U-2866. (**official** for chip commands and IDs \[10]\[11],
//!     **single-source (legacy Virtual Jaguar)** for physical data
//!     decode, with the Romulator divergence \[5]\[7]\[13])
//!
//!     After the unlock prefix, `$A0` enables the Atmel 128-byte sector
//!     load. Supply the entire sector. Loading ends after the byte load
//!     timeout (150 µs maximum between loads). Then self-timed erase and
//!     programming take up to 10 ms and I/O7 reads as the complement of
//!     the last byte's bit 7 until completion. Atmel's product-ID
//!     transitions also specify a 10 ms wait. On AMD, `$A0` selects
//!     one byte program (clears bits from 1 to 0). Erase requires the
//!     prefix, `$80` at the first unlock address, the prefix again,
//!     then `$30` at the target 16 KiB sector or `$10` at the first
//!     unlock address for chip erase. AMD program time is 14 µs typical
//!     (1 ms maximum), erase is 1 s typical (15 s maximum), with DQ7
//!     polling and DQ6 toggling while busy. Committed flash contents
//!     persist across console and disc changes. (**official** \[10]\[11])
//!
//!     The routines ship in the Memory Track cartridge image. During CD
//!     startup the guest runs the cartridge bootstrap, which installs about
//!     2 KiB of NVM code in DRAM and returns control to the CD BIOS.
//!     An installed module exposes the longword `_NVM` at `$2400` and
//!     the 68000 entry at `$2404`. Games call it with JSR, a word opcode
//!     followed by stack arguments, and receive a signed 32-bit result in
//!     D0. Initialize takes an application name and a 16 KiB work area.
//!     The guest code implements files and issues the physical flash commands.
//!     Holding Option at boot opens the cartridge's manager. Feed the
//!     original cartridge image via the board map and execute its
//!     instructions. Virtual Jaguar installs a host dispatcher in both
//!     CD boot modes. Its HLE save results cannot verify cartridge
//!     bootstrap, guest NVM code or physical flash timing (U-2866).
//!     (**official** for ABI and manager \[12], **single-source (Virtual
//!     Jaguar / Skunkboard documentation)** for bootstrap and size \[5]\[12])
//!
//! 12. **Virtual Light Machine.** The retail CD BIOS contains the player
//!     and VLM. The 68000 runs the player/control code, Jerry's DSP
//!     services the serial audio and position stream, and the Jaguar video
//!     hardware draws the visualization. Supply a valid audio TOC, DSA
//!     transport, external-clock stereo PCM and Q subcode synchronized
//!     with the samples. In the baseline the player arms SBCNTRL with
//!     `$00F2`. SUBDATA's low word carries the Q byte in bits 15–8,
//!     valid in bit 4 and its index (0–11) in bits 3–0. Repeated reads in
//!     the same slot return the same byte. ADR 1 frames carry the track
//!     type, track/index and relative/absolute positions (BCD time), plus
//!     the inverted Red Book CRC. VLM uses a CRC-valid Q frame indicating
//!     an audio track to unmute. The other subcode channels and event
//!     timing are U-2862. (**official** for the player \[15], **single-source
//!     (Virtual Jaguar)** for the recovered subcode contract \[4]\[5],
//!     **single-source (`BigPEmu`)** for end-to-end feature support \[14])
//!
//! ## Known unknowns
//!
//! - U-2860 — Butch decode, FIFO lanes, threshold and phase at under/overflow.
//! - U-2861 — DSA turnaround, state/time codes and long TOC framing on a real drive.
//! - U-2862 — Full subcode packing, time-match, CIRC and interrupt rearm.
//! - U-2863 — Mechanism and console reset edges across real lid/media changes.
//! - U-2864 — Unmodified firmware pairings and cold-boot milestones on each board.
//! - U-2865 — CD EEPROM CS polarity, factory data and actual ready/busy cycles.
//! - U-2866 — Physical Memory Track selection, flash lanes and ROM-to-RAM handoff.
//! - U-2867 — External serial-clock switching, idle and 2× data-mode timing.
//!
//! ## References
//!
//! 1. Atari Corp., *Jaguar CD-ROM*, 16 May 1995 developer-manual scan,
//!    printed pp. 1–14 and 27–31; public copy in Atari Jaguar Developer
//!    Reference, <https://asterick.github.io/jag-docs/sources/CD-ROM.pdf>.
//! 2. Atari Corp., *JAGCDROM.SCH*, drawing 500449 rev C, public schematic
//!    scan, sheets CDMICRO, DECODER and CONN, in Atari Jaguar Developer Reference,
//!    <https://asterick.github.io/jag-docs/sources/Schematics/Jaguar%20CD%20ROM.pdf>.
//! 3. Philips Optical Storage, *DSA Interface Bus Protocol & DSA Command
//!    Set, Premium 10501*, P10501A08, 23 Apr 2001 draft, §§2–3. Applies to a
//!    related mechanism; Jaguar-specific behavior takes precedence.
//!    <https://d1.amobbs.com/bbs_upload782111/files_17/ourdev_469395.pdf>.
//! 4. Virtual Jaguar libretro v3.16.0,
//!    `128e158ea460cdf0ff76b1341b7ff12f1bc6c78e`,
//!    [controller source](https://github.com/libretro/virtualjaguar-libretro/blob/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/src/cd/cdrom.c).
//!    `src/cd/cdrom.c:55–165,167–295,440–521,880–940,983–1185,1199–1643,`
//!    `1657–2066,2095–2244,2287–2385`; `src/jerry/jerry.c:345–427`;
//!    `src/jerry/dsp.h:72–74`.
//! 5. Same Virtual Jaguar pin, [CD behavior notes](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e/docs).
//!    `src/cd/cdintf.c:592–769,2188–2235`; `src/cd/jagcd_bios.c:1–8,266–287`;
//!    `src/core/jaguar.c:439–454,585–700`; `libretro.c:6393–6527,7632–7691`;
//!    `libretro_core_options.h:635–660,826–853`;
//!    `docs/cd-known-issues.md:41–59,113–130`;
//!    `docs/vlm-audio-cd-plan.md:699–748`; `docs/memory-track.md:21–66,97–116`.
//! 6. MAME `492ba87b59b1c76884736f05c209c36cf4d59270`,
//!    [Jaguar Butch device](https://github.com/mamedev/mame/blob/492ba87b59b1c76884736f05c209c36cf4d59270/src/mame/atari/jaguar_butch.cpp)
//!    `src/mame/atari/jaguar_butch.cpp:5–18,43–72,92–149,165–224,225–388`;
//!    `src/mame/atari/jaguar.cpp:1302–1329,1745–1756`. Partial CD model.
//! 7. MiSTer Jaguar `f6c847f02059179bc4feb5aa4fdb25f951d4ca39`,
//!    [Butch FPGA model](https://github.com/MiSTer-devel/Jaguar_MiSTer/blob/f6c847f02059179bc4feb5aa4fdb25f951d4ca39/rtl/Butch/butch.v),
//!    `rtl/Butch/butch.v:126–172,347–380,485–517,2087–2111,2233–2260,`
//!    `2688–2712,2816–2819`; `Jaguar.sv:1192–1199,1351–1416`.
//! 8. Atari Corp., *Jaguar Technical Reference Manual*, rev 8, memory map,
//!    I/O and synchronous serial sections. Hill Software scan,
//!    <https://hillsoftware.com/files/atari/jaguar/jag_v8.pdf>.
//! 9. Microchip, *93AA46A/B/C, 93LC46A/B/C, 93C46A/B/C 1-Kbit Microwire
//!    Compatible Serial EEPROM*, DS20001749, instruction set and timing,
//!    <https://www.mouser.com/datasheet/2/268/93AA46A_B_C_93LC46A_B_C_1_Kbit_Microwir-3442929.pdf>.
//! 10. Atmel, *AT29C010: 1-Megabit (128K × 8) 5-Volt Only CMOS Flash
//!     Memory*, device operation, program timing and software commands,
//!     <https://mm.digikey.com/Volume0/opasdata/d220001/medias/docus/1126/AT29C010.pdf>.
//! 11. AMD, *`Am29F010`*, publication 16736 rev G/+2, March 1998,
//!     command definitions, write status and §Erase and Programming Performance,
//!     <https://www.backoldgaming.com/data/medias/files/29f010/29F010.pdf>.
//! 12. Atari Corp., *Non Volatile Memory — Bios calls*, preliminary
//!     specification, 16 Feb 1995, public Skunkboard mirror,
//!     [`nvmbios.rtf`](https://github.com/cubanismo/skunk_mtrk/blob/869f45c0627a99a509002fc39ed4a6648249b651/nvmbios.rtf).
//!     Same repo, `README.md:34–64,175–179`, for the bootstrap/manager,
//!     and Atari's [Memory Track user guide](https://atari-computermuseum.de/archiv/manuals/j8911.pdf).
//! 13. Virtual Jaguar libretro, historical physical flash model at
//!     `4fcf9582c60f932fad3565440b039804f7a04606`,
//!     [`src/core/memtrack.c:69–145`](https://github.com/libretro/virtualjaguar-libretro/blob/4fcf9582c60f932fad3565440b039804f7a04606/src/core/memtrack.c#L69-L145).
//! 14. Rich Whitehouse, `BigPEmu` public [CD feature description](https://www.richwhitehouse.com/jaguar/)
//!     and [pregap FAQ](https://www.richwhitehouse.com/jaguar/index.php?content=faq).
//!     Black-box product documentation only.
//! 15. Atari Corp., *Jaguar CD Multimedia Player User's Guide*, VLM
//!     and audio-player sections; public [manual index](https://wiki.retrotechcollection.com/Atari_Jaguar_Documentation).
//! 16. [CD boot observations](../../../docs/specs/jag/cd-boot.md),
//!     `docs/specs/jag/cd-boot.md:27–58`, including both expansion SHA-1s.
//! 17. Atari, August 1995, [controlled CD boot](https://github.com/cubanismo/jaguar-sdk/tree/b806b6fb8c8f18f3a0e7ce1eef841a0a212bf480/jaguar/cdboot),
//!     `jaguar/cdboot/cdboot.txt:4–16`, `jaguar/cdboot/cdgo.db:12–17`.

#![no_std]
#![forbid(unsafe_code)]

mod controller;

pub use controller::{Butch, FifoView};
