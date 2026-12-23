// SPDX-License-Identifier: MPL-2.0
//! 3DO XBUS CD drive — Matsushita CR-560 / CR-560B, CR-563 and LCCD (LKE).
//!
//! # Used in
//!
//! Panasonic FZ-1 and FZ-10, `GoldStar` GDO-101/101M and later revisions, and
//! Sanyo IMP-21J TRY. Anvil is a board/ASIC revision across models. Panasonic
//! lists the CR-560B assembly for FZ-1. Portfolio separately recognizes the
//! PC-style CR-563. See note 8 for model attribution. \[3]\[9]\[10]
//!
//! # Overview
//!
//! The mechanism sends command replies and disc bytes through independent
//! FIFOs. On the FZ-1, the OSA interface gate array connects the internal
//! mechanism to CLIO's expansion bus. CLIO supplies the host strobes and
//! controls interrupt delivery, while MADAM can transfer data to RAM. The
//! drive's rotational cadence and the transfers out of its buffer run at
//! different rates. The FZ-1 mechanism sends audio digitally to the console.
//! CD-DA playback consumes 44,100 stereo sample pairs/s at normal pitch.
//! The FZ-1 main-board audio crystal is 16.9344 MHz, or 384 times the
//! audio sample rate. The drive oscillator/divider and its phase relative
//! to the system grid remain [U-1060]. \[1]\[2]\[3]\[4]\[7]
//!
//! # Register / port map
//!
//! CLIO windows below are byte offsets from 0x03400000. Read/write selects
//! different bus transactions at the same address. Transaction pins are
//! written as electrical levels in order SEL-, CMD-, WR-. \[1]\[2]\[4]
//!
//! ```text
//! CLIO window    Read                        Write
//! 500..53f       reserved on external bus    010 select a device
//! 540..57f       001 read device poll         000 write device poll
//! 580..5bf       101 pop command reply        100 push command byte
//! 5c0..5ff       111 pop transfer data        110 push transfer data
//!
//! Poll bit       Meaning on Opera / Portfolio XBUS
//! 0 / 4          status interrupt enable / status byte available
//! 1 / 5          read-data interrupt enable / read-data chunk available
//! 2 / 6          write-data interrupt enable / write-chunk valid (0 on read-only MEI)
//! 3 / 7          local device reset control (level) / media-access latch (MDAFF, W1C)
//!
//! MEI reply S    Meaning (mask)
//! 80             door closed
//! 40             disc present
//! 20             spindle up
//! 10             command or drive error (details via 82)
//! 08, 04         unassigned here (MAME models success and playing)
//! 02             double-speed mode
//! 01             drive ready
//! ```
//!
//! MEI command and reply bytes are hexadecimal. Requests are an opcode and
//! six argument bytes, with unused bytes zero unless specified. Abort is a
//! single byte. `S` is the final drive status. The listed tagged reply
//! lengths include both opcode and `S`. Differences in evidence and shorter
//! error replies are explained below. \[3]\[5]\[6]\[7]
//!
//! ```text
//! Op  Arguments in wire order                     Reply following opcode
//! 01  mode, A2 A1 A0, 0 0                         S; seek (mode 00 LBA / 02 MSF)
//! 02  --                                          S; spin up
//! 03  --                                          S; spin down
//! 04  --                                          S, diagnostics (FZ-1 guide)
//! 05  --                                          S, no-op (FZ-1 guide)
//! 06  --                                          S; open/eject
//! 07  --                                          S; close
//! 08  no argument bytes                           S (FZ-1) or padded (Opera)
//! 09  page, P0 P1 P2 P3 P4                         S; set mode
//! 0a  --                                          no reply (FZ-1), S (Opera)
//! 0b  --                                          S (FZ-1) or padded (Opera)
//! 0c  lock (00 unlock / 01 lock), then zeros        S; candidate lock command
//! 0d  action (00 pause / 80 resume), then zeros     S; candidate pause/resume
//! 0e  start M S F, end M S F                       S; play by time
//! 0f  start track/index, end track/index, 0 0       S; play by track
//! 10  A2 A1 A0, variant byte, N1 N0               S after data drains; see note 4
//! 11  --                                          candidate subchannel inquiry
//! 80  --                                          AA 55 S; interface data-path check
//! 82  --                                          eight sense bytes, S (10 total)
//! 83  --                                          BE16 manufacturer, device, revision,
//!                                                 flags, driver-table word count, S
//! 84  page, then zeros                             three page bytes, S (Opera)
//! 85  --                                          00, lead-out M S F, 00 00, S (Opera)
//! 86  --                                          header inquiry (FZ-1: 6 total)
//! 87  --                                          position Q reply (see note 6)
//! 88  --                                          UPC inquiry (FZ-1: 10 total)
//! 89  --                                          ISRC inquiry (FZ-1: 12 total)
//! 8a  --                                          ten disc-code bytes, S (Opera)
//! 8b  --                                          disc type, first track, last track,
//!                                                 lead-out M S F, S (8 total)
//! 8c  00, track, then zeros                        00, ADR/control, track, 00,
//!                                                 start M S F, 00, S (10 total)
//! 8d  --                                          validity, session M S F, 00 00, S
//! 8e  device-specific                              optional device-driver transfer
//!
//! Page (09/84)   Parameter order for 09
//! 00             density, BE16 byte length, flags, 00
//! 01             recovery policy, retry count, 00 00 00
//! 02             stop timer, then zeros
//! 03             speed (00 = 1x, 80 = 2x), pitch high, pitch low, 00 00
//! 04             chunk size, then zeros
//! 05             source and channel/level byte pairs; see note 6
//!
//! Motion state       Events and observable changes
//! Open               No readable media or spindle; close leads to empty or loading.
//! Closed, empty      Device responds to bus queries; media commands report absence.
//! Loading/spin-up    Media/door can be present while focusing, spinning or reading TOC.
//! Ready/stopped      A closed, loaded drive retains media when the spindle stops.
//! Ready/spinning     TOC and addressed reads can proceed; seek changes position.
//! Reading            Data-valid follows staged bytes; final status follows drain.
//! Playing/paused     Position advances while playing and holds when playback pauses.
//! Open/reset/abort   Invalidate the affected transfer; reopen/spin or issue a new read.
//!
//! Sector representation   Offsets and sizes from start of sector
//! Mode 1 cooked           000..7ff = 2048 payload bytes
//! Mode 1 raw              000..00b sync, 00c..00e BCD MSF, 00f mode (01),
//!                         010..80f payload, 810..813 EDC, 814..81b zero,
//!                         81c..8c7 P parity, 8c8..92f Q parity (2352 total)
//! CD-DA                   000..92f = 588 16-bit stereo sample pairs
//! P-W subcode             Separate 96 packed symbols/frame when captured;
//!                         position Q is 12 bytes including its CRC.
//! ```
//!
//! State names summarize mechanism behavior. They are distinct from the
//! numbered LCCD reports in note 8. Sector parity P/Q and subcode P/Q are
//! independent. \[1]\[3]\[4]\[5]\[7]
//!
//! # Behaviour and quirks
//!
//! 1. **Selection and enumeration** (`official`). Start-up assignment uses
//!    position in the IDIN/IDOUT chain. A device counts strobes until its
//!    identity input is asserted, then passes identity to the next position.
//!    The external device stays selected until a new selection transaction.
//!    Portfolio discovers device capabilities by sending 0x83, independently of
//!    whether the tray contains a disc. For a tagged native MEI reply, the
//!    manufacturer/device pair is 0x0010/0x0001. The next three BE16 words
//!    are revision, manufacturer flags and driver-table length in words.
//!    Portfolio also reads old untagged replies and checks bit 3 (`0x08`) of
//!    the final status byte as `XBUS_STATUSERR`, marking the device dead if
//!    set (official vendor source \[3] `xbusdevice.c:1055,1185-1188`). \[1]\[2]\[3]
//!    `consensus`. Opera and MAME use this MEI pair (`0x0010`/`0x0001`),
//!    return twelve bytes with `ManuRevNum = 0x0000` (Opera \[4]
//!    `opera_cdrom.c:98,136`, MAME \[5] `cr560b.cpp:776-777`), and keep
//!    status byte bit 3 clear on valid replies; Portfolio accepts MEI
//!    `0x0010`/`0x0001` directly regardless of revision and separately matches
//!    CR-563 by revision `0x3633` (official vendor source \[3]
//!    `CDROMDriver.c:678-685`). `single-source (Opera)`. Select by the low nibble, use unit 0
//!    for the internal drive, retain bit 7 as a timing selector, and model
//!    the controller reply at unit 15 independently. Opera's stock absent
//!    slot can raise a bus abort. MAME routes drive operations through
//!    unit 0, and its DMA path explicitly works around selection handling.
//!    Electrical and per-board details remain [U-1061]. \[4]\[5]
//!
//! 2. **FIFO handshakes and interrupts** (`official`). Outside the console,
//!    INT- and RDY- are distinct signals. INT- advertises work, RDY- qualifies
//!    bus reads and also signals media access. Inside the FZ-1, the
//!    corresponding drive-side status-valid, data-valid and media-change
//!    signals enter the OSA. The external bus specification uses a global
//!    interrupt enable, active-low status/chunk validity and a write-one
//!    media-access acknowledgement. Poll reads leave the flags alone.
//!    The device can assert INT- even when deselected. A chunk interrupt
//!    clears as the FIFO drains below the chunk threshold. A final short
//!    chunk can be advertised through completion status. The bus example
//!    bounds status publication to 30 microseconds of the final data IRQ.
//!    Empty FIFO reads have unspecified data and leave device state alone.
//!    These are the external signals and rules. The CLIO-facing table
//!    describes the emulator baseline. \[1]\[2]\[3]
//!    `single-source (Opera)`. Status or read-data valid with its interrupt
//!    enable can assert the CLIO XBUS FIQ source (mask 0x04). Poll bit 6
//!    (`0x40`) is **write-chunk valid** (`XBUS_POLL_WRIT_VALID`, official
//!    vendor source \[3] `clio.h:86`, `xbusdevice.c:959`) — **not** a tray
//!    attention flag — and must remain `0` on read-only MEI CD-ROM drives so
//!    Portfolio's `cExpInt` never misinterprets tray transitions as a writable
//!    FIFO. Opera still includes poll bit 6 (`0x40`) paired with interrupt-
//!    enable bit 2 (`0x04`) in its FIQ predicate (`opera_cdrom.h:104,108`,
//!    `opera_cdrom.c:57,4303-4306`, `opera_xbus.c:94`), while its read-only
//!    CD-ROM device never asserts bit 6. Draining the last reply byte lowers status valid. Draining
//!    a data chunk lowers data valid unless data are already available for
//!    the next chunk. The DMA completion source (mask 0x20000000) is
//!    independent. MAME drives the host interrupt from status enable and
//!    routes media-change and data request separately. Its DIPIR read path
//!    uses programmed I/O, while the OS driver uses DMA. Use the same
//!    guest byte stream for both paths and preserve progress across stalls.
//!
//!    **Settled Stage 2 `WR_POL` bit 3 (`POLL_RESET_CTL`) & `MDAFF` (bit 7)
//!    contract (`U-1078`):**
//!    - **Power-on and `EXPRST` release:** At power-on reset and on the
//!      falling edge (`1 -> 0`) of CLIO `ExpCtl.EXPRST`, the drive MUST latch
//!      `MDAFF` (`POLL` bit 7 = `1`) regardless of whether a disc is inserted
//!      (official *Opera Hardware Specification* §3.22.1 p. 103; Opera \[4]
//!      `opera_cdrom.c:2685`; *divergence:* MAME \[5] `cr560b.cpp:151-155`
//!      pulses media change at reset only when a disc is present). Stock FZ-1
//!      BIOS's `GrabXBus(0)` (official vendor source \[3]
//!      `xbusdevice.c:280-310`) requires `POLL & 0x80` at cold boot to
//!      acknowledge `MDAFF` (`WR_POL |= 0x80`), latch CLIO `DIPIR1`, and
//!      invoke `SoftReset()` into ROM DIPIR.
//!    - **`WR_POL` bit 3 (`XBUS_POLL_RESET`) local reset:** Rising edge
//!      (`0 -> 1`) resets the drive's FIFOs, cancels any active transfer or
//!      playback, clears error/sense state, and resets mode pages to defaults
//!      while preserving physical door and mounted media; it does **not**
//!      clear `MDAFF`. While bit 3 remains `1`, the drive is held in local
//!      reset (ignoring commands and returning `0` on status/data reads). On
//!      falling edge (`1 -> 0`), the drive releases local reset and **latches
//!      `MDAFF = 1`** (official *Opera Hardware Specification* §3.22.1 p. 103;
//!      Opera \[4] `opera_cdrom.c:2736-2753,4274-4275,4309-4355`; required by
//!      Portfolio DIPIR abort recovery in \[12] `cdipir.c:1980-1983`).
//!    - **`WR_POL` bit 7 (`XBUS_POLL_MEDIA_ACCESS`):** Write-1-to-clear
//!      `MDAFF` (only after CLIO has sampled `MDAFF` during `WR_POL` to latch
//!      `DIPIR1`/`DIPIR2`).
//!
//!    The actual edge ordering and DMA grant timing remain [U-1060]. \[4]\[5]
//!
//! 3. **Command completion and sense** (`official`). The FZ-1 guide specifies
//!    one-byte abort, seven-byte normal writes, two-byte abort/flush
//!    replies, no reset response and a twelve-byte reply without an opcode
//!    tag for Sub-Q. Use that framing for the documented FZ-1 profile.
//!    The external bus describes fixed-length replies even on error.
//!    The archived Portfolio driver also handles short responses.
//!    \[1]\[2]\[3]
//!    `single-source (Opera)`. Replies have an opcode tag, payload when
//!    present, then S. An error sets 0x10, clears ready and may immediately
//!    follow the tag. Abort and flush cancel read-ahead and return padded
//!    31-byte status replies. Reset clears transport and returns a tagged
//!    two-byte reply. Mode Set (`0x09`) cancels any active data transfer before
//!    applying the mode page, except when updating page `0x03` (drive speed)
//!    during active CD-DA streaming (Opera \[4]
//!    `opera_cdrom.c:898-906,3411-3425`).
//!    MAME leaves abort unfinished and reset/flush
//!    unimplemented. Its 0x05 reports drive status. Opera rejects both 0x04
//!    and 0x05. Preserve the documented FZ-1 framing when modeling
//!    that profile. Use the Opera forms for its compatibility baseline.
//!    The differences remain open for hardware confirmation in [U-1062].
//!    \[1]\[4]\[5]
//!    `official (vendor source)`. Sense code values are 00 success,
//!    01 retry recovered, 02 ECC recovered, 03 not ready, 04 TOC unreadable,
//!    05 unrecovered read, 06 seek failure, 07 tracking failure, 08 RAM,
//!    09 diagnostic failure, 0A focus, 0B spindle, 0C data path, 0D address,
//!    0E command field, 0F end of address range, 10 track mode, 11 media
//!    changed, 12 reset, 13 ROM, 14 command, 15 disc absent/removed,
//!    16 hardware, and 17 illegal request. \[3]
//!    `single-source (Opera)`. 0x82 repeats the last sense code in its eight
//!    payload bytes and consumes the recorded sense. MAME returns zero
//!    sense bytes. Real sense byte roles and persistence remain [U-1062].
//!    \[4]\[5]
//!
//! 4. **Addressing and transfer** (`official`). Mechanical frame time is
//!    75 frames/s and 60 s/min. In the program area, absolute MSF 00:02:00
//!    corresponds to LBA 0. For a decoded MSF triple, LBA is
//!    `(60*m + s)*75 + f - 150`. Keep track-relative time and pregap
//!    countdowns separate from absolute time. Raw headers and on-disc
//!    position Q use BCD. Portfolio's MEI command MSF is binary. Its driver
//!    takes a device offset in absolute frames, with the filesystem mount
//!    supplying 150 as the CD volume base. The driver and Opera put a BE24
//!    count at bytes 4–6 of 0x10 in that path.
//!    MAME and the drive survey instead treat byte 4 as 00 for MSF or 01
//!    for BE24 LBA and use bytes 5–6 as a BE16 count. Both implementations
//!    agree for ordinary MSF reads with byte 4 zero. Both defer completion
//!    until the last bytes drain, while the general bus spec permits status
//!    with residual data still in the FIFO. \[2]\[3]\[4]\[5]\[6]\[7]
//!    `single-source (Opera)`. Use the Portfolio MSF/count interpretation
//!    for native MEI and reject an out-of-range nonempty request without
//!    wrapping. Opera clamps valid binary MSF below 00:02:00 to image LBA
//!    zero, while MAME rejects negative program LBAs. Keep explicit pregap
//!    handling in the normalized timeline. Opera also returns illegal
//!    request for standalone 0x01. MAME
//!    recognizes both seek selectors in the table and acknowledges them
//!    without modeling seek movement. Keep the two byte-4 interpretations
//!    tied to their respective command formats.
//!    Address negotiation and standalone seek remain [U-1062]. \[4]\[5]
//!
//! 5. **Sector mode and disc metadata.** `official`. 2048-byte Mode 1 reads
//!    return user bytes beginning at raw offset 16. The normal data path and
//!    2352-byte CD-DA reads are distinct. A raw data frame in an image
//!    establishes the on-media layout, while the selected drive mode controls
//!    the wire layout. MEI page 00 selects a data density and requested size.
//!    Its optional subcode/error flags are 0x40/0x80 in the Opera baseline,
//!    which can pad the added bytes in its read callback path. MAME maps
//!    2352-byte requests to the audio track type. The archived LCCD driver
//!    accepts 2048-byte cooked, 2352-byte raw-style and 2448-byte data
//!    plus subcode Mode 1 requests. It extracts user bytes from a native
//!    buffer after a four-byte drive header and prepends sync to its raw
//!    view. Thus guest-request sizes alone do not prove drive wire layout.
//!    See [U-1065] for raw data and alternate transfer formats. \[3]\[4]\[5]\[7]\[8]
//!    `consensus`. 0x8B identifies the disc type, track range and lead-out.
//!    0x8C returns a track's start and ADR/control, which distinguishes data
//!    from audio. `single-source (Opera)`. 0xAA is its lead-out selector.
//!    MAME uses 0x00 for a summary containing first/last track and lead-out.
//!    Opera's 0x85 has eight bytes including tag/status, while the survey
//!    and FZ-1 guide list seven. 0x84 has five bytes in Opera and seven
//!    in the FZ-1 guide.
//!    **Settled Stage 2 `0x8D` Read Session Information contract (`U-1078`):**
//!    Stock Portfolio `cdromdipir` (`MultiSession()`, official vendor source
//!    \[12] `cdromdipir.c:400-406,585-590`) tests `statbuff[1] & 0x80` and
//!    rejects the disc as a multisession Trojan if bit 7 is set. Accordingly,
//!    for ordinary **single-session** discs, `0x8D` MUST return validity byte
//!    `0x00` and zero session MSF
//!    (`[0x8D, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, S]`, consensus on byte 1 =
//!    `0x00`: Opera \[4] `opera_cdrom.c:1715-1716,4003-4018`, MAME \[5]
//!    `cr560b.cpp:985`; Opera zeroes MSF bytes `2..4` whereas MAME writes
//!    lead-out MSF). Set bit 7
//!    (`0x80`) and the binary session-start MSF ONLY when the mounted disc is
//!    genuinely multisession. Opera rejects header, UPC and ISRC, and returns a zero-filled
//!    disc-code payload on ready media. Its native MEI identification has
//!    no downloadable driver flag. The general XBUS patent assigns 0x87 to that optional
//!    transfer. The CD-ROM path uses 0x87 for Q and 0x8E for its driver
//!    inquiry. Use documented FZ-1 lengths where specified and keep the
//!    remaining reply layout questions in [U-1065]. \[1]\[2]\[3]\[4]\[5]\[6]
//!
//! 6. **Audio transport and position Q** (`official`). The normal FZ-1 audio
//!    path is digital. At 1x, 75 frames/s of 588 stereo pairs yields the
//!    44.1 kHz PCM stream. The pinned Opera notes describe the ordinary
//!    guest player reading audio sectors with 0x10 and feeding DSPP. That
//!    path uses guest playback timing even when buffered bytes arrive in
//!    bursts. \[1]\[4]\[7]
//!    `single-source (Opera)`. On spinning media, 0x0E starts a position
//!    timer for an MSF interval (FF FF FF end selects lead-out) or stops
//!    it if both endpoints are zero. 0x0F uses the start track through the
//!    end track, ending at the next track start or lead-out. It ignores
//!    the index arguments. MAME plays via its own audio output and models
//!    extra playing/success bits. Its direct path also leaves track indices
//!    unimplemented. Opera replies to 0x87 with tag, 00, control/ADR,
//!    BCD track, BCD index, binary absolute MSF, binary relative MSF and
//!    S (12 bytes). In pregap it uses index zero and counts down toward
//!    the track start. This is a drive reply, distinct from raw Q and
//!    its CRC. This tagged emulator form differs from Panasonic's untagged
//!    FZ-1 reply. MAME has no 0x87 handler. \[1]\[4]\[5]\[7]
//!    `single-source (drive survey)`. 0x0D with 00/80 is pause/resume.
//!    0x09 page 05 has the reported stereo shape `09 05 00 01 LL 02 RR`.
//!    Use these as leads only. Opera rejects pause and page 05, and
//!    MAME lacks both. Gain scaling, silence/status semantics and index
//!    boundary behavior remain [U-1063]. \[4]\[5]\[6]
//!
//! 7. **Native speed, burst service and per-BIOS ceiling (D5).**
//!    `official`. Panasonic specifies a 32 KB buffer, 1x and 2x operation,
//!    and up to 4 MB/s from that buffer on FZ-1. Physical data cadence is
//!    75 or 150 sectors/s (13.333 or 6.667 ms/sector), yielding 150 or
//!    300 KiB/s of Mode 1 user bytes before seeks/retries. A ready sector
//!    can drain at host bus rates while the next optical sector is still
//!    being acquired. Panasonic's quoted typical double-speed random
//!    access and full access times, 350 ms and 750 ms, describe typical
//!    physical mechanism performance.
//!    The FZ-10 is also rated 2x with a 32 KB buffer. \[1]\[7]\[9]
//!    `official (vendor source)`. The MEI driver can request 1x or 2x.
//!    The archived source selects 2x by default through a build option.
//!    Its watchdog can refresh on data progress. The LCCD driver defaults
//!    to 2x and uses 2x for TOC reads. Its early initialization has its own polling
//!    budget. The archived values describe that software revision.
//!    \[3]\[8]
//!
//!    ```text
//!    Retail firmware group   Supported evidence             Native project ceiling
//!    FZ-1 regional ROMs      FZ-1 1x/2x specification        2x, honor guest's 1x
//!    FZ-10 regional ROMs     FZ-10 owner specification      2x, honor guest's 1x
//!    GoldStar GDO-101(M)     GDO-101M 2x specification      2x, honor guest's 1x
//!    Sanyo TRY IMP-21J       shared-mechanism report        2x provisional
//!    Anvil retail revisions  Portfolio LCCD 1x/2x driver   2x provisional by ROM
//!    ```
//!
//!    `unknown`. Exact boot-time requested modes, minimum waits and maximum
//!    tolerated production/burst rates by stock BIOS hash are [U-1060].
//!    `single-source (Opera)`. The stock option is 2x and honors a guest
//!    1x request. Opera also compensates simulated data pacing for host
//!    overhead, models its own CD-DA read-ahead, and moves whole DMA requests
//!    in its CLIO callback. MAME uses a frame timer at 75 times its speed
//!    setting and starts at 1x. Neither supplies measured per-ROM deadlines.
//!    \[4]\[5]\[9]\[10]
//!    **Project policy.** Default to native timing, use bounded backpressure
//!    and deterministic scheduler time for sector production and FIFO
//!    draining, and preserve guest CD-DA pitch. Above-native data cadence is
//!    an explicit ADR-0005 enhancement, included in savestate/movie/netplay
//!    identity and ineligible for native integrity claims. \[11]
//!
//! 8. **Drive families** (`official (vendor source)`). Native MEI and
//!    the CR-563-compatible identification take different driver branches.
//!    The latter can report an ASCII model ID and uses slower XBUS transfer
//!    timing and emulated media-access signaling in the guest driver.
//!    That is a host-bus adjustment. The separately identified LCCD
//!    (manufacturer/device 0x1000/0x0050) has variable-length packets, a
//!    speed command 0x04 with 01/02 modes, transport 0x08 with 00/01/02/03
//!    open/stop/pause/play, and seek 0x09. Asynchronous report tags 0x1B,
//!    0x1C and 0x1D identify mechanism state, Q and switches respectively.
//!    Reported states 0/1/2/3 are open/stopped/paused/playing, 4/6 are
//!    opening/closing, 7 is stopped and focused, 8/9/B/D/F are stopping,
//!    focusing, spinning up, seeking and settling, and 5/A/C/E report a
//!    stuck door, focus error, unreadable disc and seek error. The source
//!    handles stable stopped states differently on drawer and clamshell
//!    mechanisms and exposes dedicated Anvil CD DMA. \[3]\[8]
//!    `single-source`. The `GoldStar` GDO-101M has a drawer and shares a
//!    Sanyo mechanism with the TRY according to the repair survey. FZ-10
//!    uses a top cover per Panasonic. The MAME registrations reuse the
//!    CR-560B config for multiple models. Opera advertises native MEI.
//!    Installed mechanisms, exact bus identities and the LCCD/MEI boundary
//!    require board-specific evidence. Portfolio documents the alternate
//!    protocol as LCCD. Correlate the LKE designation with board markings
//!    under [U-1061].
//!    \[3]\[4]\[5]\[8]\[9]\[10]
//!
//! 9. **Door, media change and empty drive** (`official`). The FZ-1 has a
//!    media-change signal and separate door, media and spin indications.
//!    A drive may be closed and empty. The ROM application dispatcher has
//!    different routes for no disc, a game and an audio CD. \[1]\[3]\[12]
//!    `single-source (Opera)`. Opening cancels outstanding data and
//!    exposes door/disc/spindle clear. Explicit close cancels the old
//!    transfer and latches media access, though that handler sets disc
//!    and spin unconditionally. Its separate media refresh derives presence
//!    from the front end. MAME leaves software drawer commands unimplemented
//!    and changes status on its media-device load/unload. \[4]\[5]
//!    **Project policy.** Model door and mounted media independently. On
//!    open or replacement, invalidate unread data, TOC, read-ahead and
//!    playback from the previous disc, and latch `MDAFF` (`POLL` bit 7 = `1`)
//!    without setting `POLL` bit 6 (`XBUS_POLL_WRIT_VALID` stays `0`). Latch
//!    `MDAFF = 1` at power-on and on `EXPRST` / `POLL_RESET_CTL` release as
//!    specified in note 2. Closing empty must keep disc/spin
//!    clear and supply no sectors. Leave the guest in charge of the menu
//!    and error display. An all-audio disc has a usable TOC and PCM, with
//!    no `OperaFS` game-data track. The ordering/debounce of edges remains
//!    [U-1064]. \[1]\[11]\[12]
//!
//! 10. **Media admission and integrity.** **Project policy.** Use the common
//!     disc timeline and frame source. Ordinary CUE/BIN can retain multiple
//!     files, indexed mixed-mode tracks, audio PCM, flags and stored INDEX
//!     00 bytes. An explicit virtual PREGAP has timing with synthesized
//!     content. A Mode 1/2352 BIN can retain sync, header and EDC/ECC as
//!     supplied. Mode 1/2048 retains payload only. A 2352-byte frame and
//!     ordinary CUE carry no captured 96-symbol P–W stream, so inferred
//!     position Q and empty R–W remain synthetic. \[7]\[13]\[14]
//!     CHD preserves the tracks and the pregap/postgap metadata represented
//!     by its source and track record. Per-track type distinguishes cooked
//!     and raw main bytes, and available `RW/RW_RAW` data can retain subcode.
//!     Subtype NONE provides no captured Q or R–W. CHD made from a capture
//!     without subcode cannot restore it. CHD metadata alone does not carry
//!     arbitrary CUE indices or every control flag. Bare ISO is a sequence
//!     of 2048-byte data payloads, with a synthesized single-track TOC and
//!     position subcode. The extension supports an `OperaFS` data track just
//!     as it supports ISO 9660 and does not establish a filesystem. \[7]\[13]\[14]
//!     Keep evidence per representation. A supplied valid EDC/ECC proves
//!     internal consistency of those supplied sector bytes. A synthesized
//!     header, EDC/ECC or Q proves only consistency of the reconstruction.
//!     Container checksums and canonical identity cover the bytes and
//!     metadata that were supplied or that the normalization policy defines.
//!     They do not prove optical provenance, capture of untouched subcode,
//!     physical media behavior or guest boot authentication. \[7]\[11]\[13]\[14]
//!
//! 11. **Stock boot authentication (D11).** `official (vendor source)`.
//!     Firmware DIPIR discovers the disc device and reads boot metadata
//!     through the drive. It reads a volume label and a boot record table
//!     (ROM tags). Records describe component locations, lengths and version
//!     information. The cited retail-oriented path authenticates a
//!     disc-resident CD-DIPIR bootstrap, validates a signature binding
//!     the label, table and bootstrap, decodes the protected bootstrap
//!     block, verifies the decoded code, and invokes the authenticated
//!     loader. Verified OS components contain a payload and a 64-byte RSA
//!     signature trailer, which can straddle sectors. The verifier digests
//!     the payload and checks its signature with a firmware-held public key.
//!     The source contains
//!     signed application-digest and launch-file verification paths as
//!     build-specific features. The verified boot path selects the OS and
//!     support components, then the Portfolio shell opens the disc's
//!     `LaunchMe` entry for a game. The word “encrypted” in period mastering
//!     material covers authentication and protected loader handling. RSA
//!     signatures authenticate their covered bytes, and ordinary `OperaFS`
//!     files remain readable through the sector path. \[12]\[15]\[16]
//!
//!     ```text
//!     Retail firmware group   Established boot evidence
//!     Panasonic FZ-1/FZ-10   Portfolio source gives the common DIPIR flow;
//!                            it includes PAL OS-version gating as a build choice.
//!     GoldStar GDO-101(M)    Separate firmware identity; individual builds'
//!                            launch and component checks require correlation.
//!     Sanyo TRY IMP-21J      Separate firmware identity; individual builds'
//!                            launch and component checks require correlation.
//!     Anvil retail revisions Separate watchdog/reset and LCCD handling appear
//!                            in source; cryptographic policy needs ROM mapping.
//!     ```
//!
//!     `unknown`. The published source families and MAME's BIOS inventory
//!     do not establish which exact retail firmware hashes bind each
//!     optional authentication stage. [U-1067] tracks stock behavior on
//!     ordinary, known-provenance media. Anvil marks silicon, so Panasonic
//!     and `GoldStar` families may also have an Anvil row. \[5]\[8]\[12]\[15]
//!     **Project policy.** Supply unchanged sector bytes and let the user's
//!     stock BIOS make all boot decisions. A readable CD-R can carry either
//!     authenticated or unauthenticated content. Optical readability is a
//!     mechanism/media property ([U-1066]). Guest acceptance also depends on
//!     firmware authentication and media policy. Stock homebrew boot
//!     qualification requires known, appropriately authenticated media.
//!     The main path uses unmodified BIOSes. Any future
//!     bypass requires an opt-in registered hack and a decision in the
//!     family ADR (#451). \[1]\[9]\[11]\[12]\[15]\[16]
//!
//! 12. **Research provenance.** Static exposure to the sources below
//!     includes pinned Opera and MAME code and original Portfolio vendor
//!     source (including the `U-1078` cold-boot XBUS/DIPIR/MEI handoff
//!     audit). The Stage 1 researchers who authored and updated this
//!     specification will NOT implement these components (`top-clio` or
//!     `top-core`). Implement from this spec and project tests. There were no emulator
//!     or real-hardware runs and no media or BIOS dumps were examined.
//!     “Stock Opera” means the pinned revision, which exposes no per-game
//!     hack switches, with CPU at 1x, CEL at 1x, CD at 2x, SWI HLE off,
//!     stock matrix/video options and a fixed seed for future traces.
//!     Keep historical timing 1/3/5/6 and graphics-step-Y hacks off on
//!     revisions that expose them. No timing override is evidence here.
//!     FreeDO/4DO and Phoenix were not used. \[4]\[11]
//!
//! # Known unknowns
//!
//! - [U-1060] — per-BIOS speed/timeout envelope, FIFO/IRQ and DMA cadence.
//! - [U-1061] — installed drive families and XBUS enumeration by board.
//! - [U-1062] — seek/read addressing, reset/abort and sense on original MEI drives.
//! - [U-1063] — direct CD-DA controls, gain, position Q and index edges.
//! - [U-1064] — door/cover, media change and empty-drive transition timing.
//! - [U-1065] — alternate sector wire layouts and TOC/session reply details.
//! - [U-1066] — physical CD-R readability across optical mechanisms.
//! - [U-1067] — stock boot observations and firmware-to-source correlation.
//! - [U-1078] — stock FZ-1 BIOS / Portfolio XBUS `ExpCtl`, DIPIR, and MEI cold-boot handoff.
//!
//! # References
//!
//! 1. Panasonic / The 3DO Company, [FZ-1 US Technical Guide, CPD9310013G0](https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_technical_guide_us.pdf),
//!    §1 (drive ratings), §2 (CD-ROM interface), §3-1-4 (audio system),
//!    §§4-3-1–4-3-3 and Appendix A.
//! 2. The 3DO Company, [Expansion bus, WO1994016382A1](https://patents.google.com/patent/WO1994016382A1/en),
//!    figs. 2–14 and §II (assignment, transactions, poll, signaling).
//!    See also [3DO Development Repo, XBUS](https://3dodev.com/documentation/hardware/opera/xbus#transactions).
//! 3. The 3DO Company, archived Portfolio OS vendor source at
//!    [bee7b0c8e4287083c73cb5497b658880c9e7af8e](https://github.com/trapexit/portfolio_os/tree/bee7b0c8e4287083c73cb5497b658880c9e7af8e).
//!    `src/kernel/includes/clio.h:80-96`,
//!    `src/filesystem/includes/cdrom.h:35-112,136-175,265-291,402-425`,
//!    `src/app/oper/xbusdevice.c:280-310,959-966,1055,1159-1192`,
//!    `src/app/oper/CDROMDriver.c:24-65,268-294,353-405,670-747,807-838,929-966,980-1041,1418-1453,1472-1551,1790-1803,1829-1928,2434-2445`,
//!    `src/filesystem/MountFileSystem.c:435-445`.
//! 4. libretro, Opera at
//!    [ad9d717a44076282f059830ddf52f716bbd844d2](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2).
//!    `libopera/opera_xbus.c:38-52,74-165,179-205,221-255,271-296,315-355`,
//!    `libopera/opera_clio.c:389-447,649-670,837-844,1041-1088`,
//!    `libopera/opera_cdrom.h:102-109`,
//!    `libopera/opera_cdrom.c:53-64,94-146,395-404,460-507,543-812,860-917,923-1159,1275-1298,1665-1725,2680-2692,2736-2781,2813-2928,3310-4023,4066-4189,4242-4389`,
//!    `libretro.c:177-180,667-702`,
//!    `libretro_core_options.c:67-185,256-275,326-333`.
//! 5. MAME at
//!    [043dda967f580d5d926124c2f866b9e5ce46f663](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663).
//!    `src/mame/misc/3do.cpp:8-14,451-467,502-557,674-785,839-851`,
//!    `src/devices/machine/cr560b.cpp:124-208,211-273,312-373,381-452,474-595,603-723,729-783,786-995`,
//!    `src/devices/machine/cr560b.h:87-102`.
//! 6. 3DO Development Repo, [Opera CD-ROM interface](https://3dodev.com/documentation/hardware/opera/cdrom),
//!    operation, commands and sense-code sections (community survey).
//! 7. Ecma International, [ECMA-130, 2nd edition](https://ecma-international.org/publications-and-standards/standards/ecma-130/),
//!    §§14, 18, 20–22. CD-DA refers to IEC 908 / 60908.
//! 8. Portfolio OS at the revision in \[3], `src/dipir/lccddev.h:9-79`,
//!    `src/dipir/lccddev.c:241-283,1649-1726`,
//!    `src/app/oper/lccddriver.h:52-107,141-155,201-210`,
//!    `src/app/oper/lccddriver.c:533-544,662-674,2448-2496,3019-3045,3191-3234,3460-3573,4029-4089,4371-4412`.
//! 9. Panasonic, [FZ-1 service manual](https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_service_manual.pdf#page=39),
//!    §3.5. Panasonic, [FZ-10 US operating manual](https://3dodev.com/_media/documentation/manuals/panasonic_fz-10_-_operating_manual_us.pdf),
//!    CD cover and specifications. `GoldStar`, [GDO-101M owner's manual](https://www.manualslib.com/manual/4169433/Goldstar-Gdo101m.html?page=29),
//!    specifications (p. 24).
//! 10. [3DO Development Repo, console revisions](https://3dodev.com/documentation/hardware_revisions/opera/consoles).
//!     `RetroTechCollection`, [GoldStar GDO-101M boards and drive](https://wiki.retrotechcollection.com/Goldstar_GDO-101M_3DO#Boards_and_drive)
//!     and [Sanyo IMP-21J TRY drive troubleshooting](https://wiki.retrotechcollection.com/Sanyo_IMP-21J_TRY_Troubleshooting_Guide).
//! 11. `TopEmu`, [M-3DO D1, D5, D11 and D13](https://github.com/Tower-of-Power/topemu/issues/422),
//!     [A-3DO](https://github.com/Tower-of-Power/topemu/issues/451),
//!     `docs/adr/0005-presentation-enhancement-integrity.md`,
//!     `docs/process/CLEAN-ROOM.md` (3DO reference settings).
//! 12. Portfolio OS at the revision in \[3], `src/dipir/dipir.h:40-46,371-375`,
//!     `src/dipir/cdipir.c:83-99,705-750,1105-1217,1286-1354,1362-1495,1502-1530,1700-1731,1863-1876,1980-1983`,
//!     `src/dipir/cdromdipir.c:85-177,338-406,491-527,585-590,627-755,783-807`,
//!     `src/app/shell/launchapp.c:321-344,439-455,464-535`.
//! 13. GNU, [ccd2cue CUE format](https://www.gnu.org/software/ccd2cue/manual/ccd2cue.html#Cue-Sheet-Format).
//!     MAME at the revision in \[5], `src/lib/util/cdrom.cpp:263-307,532-565,771-826,980-1070`.
//!     [CHD index retention discussion](https://github.com/mamedev/mame/issues/10308).
//! 14. `TopEmu`, `crates/top-content/src/disc/mod.rs:13-91`,
//!     `crates/top-content/src/disc/chd.rs:43-65,703-829` and
//!     `crates/top-content/src/disc/model.rs:27-104`.
//! 15. The 3DO Company, Portfolio SDK, [Overview of Encryption Requirements](https://3dodev.com/documentation/development/opera/pf25/ppgfldr/smmfldr/cdmfldr/overview_of_encryption_requirements).
//! 16. `ReplayTV`, [Cryptographically signed filesystem, US8171285B2](https://patents.justia.com/patent/8171285),
//!     prior-art discussion of the 3DO disc digest hierarchy.
//!
//! [U-1060]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1060-3do-drive-speed-and-dma.md
//! [U-1061]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1061-3do-drive-variants-and-enumeration.md
//! [U-1062]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1062-3do-mei-command-variants.md
//! [U-1063]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1063-3do-cdda-controls-and-q.md
//! [U-1064]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1064-3do-tray-and-media-change.md
//! [U-1065]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1065-3do-alternate-sector-and-toc.md
//! [U-1066]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1066-3do-cdr-readability.md
//! [U-1067]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1067-3do-stock-boot-observations.md
//! [U-1078]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1078-tdo-roadrash-stock-handoff.md
