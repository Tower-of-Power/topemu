// SPDX-License-Identifier: MPL-2.0
//! ORFX kit 14 renderer and ORDBG recorder, Mega `EverDrive` PRO.
//!
//! # Used in
//!
//! `OutRun` 32X on the Mega `EverDrive` PRO, kit 14.
//!
//! The owner's v38 kit includes an RBF with SHA-1
//! `a520ef38145ffbc5027c661169aa097b621941b5` and SHA-256
//! `e2a3494875fe1c34a8486be0937490359874d7a9de461d89b7fc2864a53c884c`
//! (local digest report, 2026-12-15). The latter matches E137–139 kit 14.
//! This identifies the hardware profile independently of the program revision.
//! The model combines the SSF mapper, optional same-stem MD+ CUE, ORFX and ORDBG.
//! The SH-2s send the renderer state and copy its output to the 32X.
//! The cartridge never directly replaces the console's displayed frame.
//! \[E227–233,1259–1260, H3–9, G131–146]
//!
//! # Overview
//!
//! All device behaviour below is **single-source** from the `MicroNut99` ares
//! fork at [9a7010074fadf85f4297e5fb06b016402beb278e](https://github.com/MicroNut99/ares_android/tree/9a7010074fadf85f4297e5fb06b016402beb278e).
//! Letters identify pinned files, numbers their inclusive lines. The research
//! agent inspected those files and wrote this contract separately from the
//! implementation. Timing is a model estimate. No physical measurement was made.
//!
//! # Register / port map
//!
//! Dollar-prefixed numbers are hexadecimal. All addresses below are **local
//! byte addresses** on the cartridge bus, low 22 bits before SSF translation.
//! The SH-2 uncached base is $22000000. Each word read carries one address.
//! In a long read the lower address supplies the high word first. MD+ reads
//! take precedence. Commands are reads, with no data writes to magic ports.
//! Pass through ordinary SSF accesses while locked. ORFX and ORDBG lock
//! independently on reset. \[H20–29, E1353–1360,1459–1472,1535–1544,1674–1675]
//!
//! Read $3D3E1E, $3D3EB0 and $3D3FC2 in order to activate ORFX. Only reads in
//! $3D3E00–$3D3FFF affect progress. An incorrect one starts over, retaining
//! a first-key match. The activating read responds with zero. Activation
//! initializes work RAM, counters, buffers, flags and busy to zero, except
//! horizontal clamp 192 and no selected memory. Repeating the key preserves the
//! previous graphics snapshot and last draw duration in the reference wrapper.
//! The first SHOW or LOAD still needs SYNC. \[B125–161,224–228, M42–48]
//!
//! | Active ORFX range | Word read |
//! | --- | --- |
//! | $380000–$3BFFFF | Submit scrambled command word and return zero |
//! | $3C0000–$3D17FF | Shown picture, 35,840 words |
//! | $3D2000–$3D21FF | Shown 256-entry BGR555 slot palette |
//! | $3D2400–$3D25FF | Shown 256-word line table |
//! | $3D3000–$3D302F | Status block |
//! | $3D3C00–$3D3DFF | SYNC, returns zero |
//! | Remaining $380000–$3DFFFF | Zero |
//!
//! Status word indices are decimal. Unlisted words read zero. Counts expose the
//! low 16 bits unless a narrower field is specified. \[B154–210, H33–58,114–118]
//!
//! | Index | Value |
//! | --- | --- |
//! | 0, 1 | $4F52, $4658 |
//! | 2 | $00EC plus busy bit 0, shown buffer bit 4, failed unit bit 9, gap bit 10 |
//! | 3, 4 | Draw count, last draw duration in 20 µs units |
//! | 5, 6 | Shown allocated slot count, shown unassigned source-index count |
//! | 7, 8 | Completed CHECK count, $2000 while busy or zero |
//! | 11, 12, 13 | Duplicates, failed units, nonduplicate command reads |
//! | 16, 17 | Last SUM result, high word first |
//! | 18 | Last SUM selector bits 15:11, cumulative SUM count bits 10:0 |
//!
//! # Behaviour and quirks
//!
//! ## Command units and visibility
//!
//! SYNC discards partial commands and uncommitted writes. It clears checksum,
//! count, permission, failure, gap and suppression, sets first-word eligibility,
//! resets the scramble accumulator and records previous A17 as zero. M64–75
//! preserves the last encoded payload and a completed selection with its pointer,
//! despite the broader reset described in H30–32. A SELECT awaiting its address
//! loses its selection. \[M64–116, H21–32]
//!
//! Each new word toggles A17, starting with 1. Its decoded value is address
//! bits 16:1 XOR the low 16 bits of $9E37 times the one-based word ordinal.
//! An identical repeat of A17 and payload only increments duplicates. Repeating
//! A17 with a different payload signals a gap. Count this word, update the
//! encoded history, fail the unit and suppress decoding through the next SYNC.
//! Further nonduplicates still advance the counter and scramble phase. Failure
//! discards pending writes, removes permission and latches failure until SYNC.
//! Count each failed unit once. \[M77–101,116–150]
//!
//! Decode by high nibble at command boundaries. Parameters always take precedence.
//! The first nonduplicate word after SYNC consumes first-word eligibility.
//! \[M103–182, H65–113, B230–277]
//!
//! | Nibble | Meaning |
//! | --- | --- |
//! | 1 | SELECT memory by low three bits, following word sets word pointer |
//! | 2 | DATA, low 12 bits give following payload length, pointer advances per word |
//! | 3 | GO, bit 0 destination buffer and bit 1 selects run-length encoding |
//! | 4 | SHOW, bit 0 selects visible buffer only as first word |
//! | 5 | LOAD, capture physical graphics only as first word |
//! | 6 | CHECK, following words provide 16-bit sum then 16-bit count |
//! | 7 | SUM, low five bits select memory for checksum |
//! | Other | No effect |
//!
//! Accumulate SELECT, DATA and all their parameters modulo 65536, including
//! the two opcode words. Each contributing word revokes GO/SUM permission.
//! At most 256 data writes may await CHECK. A 257th fails and suppresses further
//! decoding until SYNC. A completed CHECK always increments its counter and
//! clears sum and count. Equality of both fields in a healthy unit commits all
//! pending writes in order and authorizes one GO or SUM. A mismatch fails without
//! rewinding the pointer. An unauthorized GO or SUM fails. A later bad CHECK
//! cannot undo previously committed writes. An empty CHECK accepts zero and zero.
//!
//! Memory IDs 0–5 are tile map ($8000 words), text ($800), sprites ($400),
//! road ($800), palette ($1000) and registers (8). Word offsets wrap at each
//! capacity. Invalid selection has no write destination. Registers 0–4 are road
//! control, tile banks 0 and 1, flags, and signed horizontal clamp. Flag bit 0
//! enables video, bit 1 adds foreground road. The reference diagnoses invalid
//! selectors and overruns separately. \[M103–182, H94–113, B234–245]
//!
//! LOAD captures three consecutive physical big-endian byte ranges in PSRAM,
//! independent of mapped windows. Sprites occupy $800000–$8FFFFF, tiles
//! $900000–$93FFFF, road $940000–$94FFFF. SUM selects all three in that order
//! when selector bit 4 is set, otherwise the selected 2048-word tile map page.
//! The checksum for both SUM and pictures adds unsigned pairs of 16-bit words,
//! first occupying the high half, modulo 2³². A final odd word has a zero low
//! half. \[H60–63,83–92, M16–40,446–458, B257–274]
//!
//! ## Compositing a 320 × 224 image
//!
//! Each row starts at palette index zero. With video enabled, later opaque
//! pixels replace earlier ones in the order road background, tile layer 1,
//! tile layer 0, optional road foreground, sprites, text. Source indices have
//! 12 colour bits and one shadow bit. \[M371–399]
//!
//! ## Roads \[M185–248]
//!
//! For road j (0 or 1), descriptor D is road RAM word $100·j + y. Bit 11
//! means solid. Road control bits 1:0 select road 0 only, both preferring 0,
//! both preferring 1, or road 1 only. The first solid road in that order fills
//! the background with $780 plus D's low seven bits. The foreground does nothing
//! if all selected roads are solid.
//!
//! The parameter index I is $100·j + y when road control bit 2 is set, otherwise
//! D's low nine bits. Colour C comes from road RAM $600 + I. Sample position is
//! (road RAM\[$200 + $200·j + I] + x − $5F8) modulo 4096. A solid road or
//! position beyond 511 produces pen 3. Otherwise read packed 2-bit pixels,
//! high pair first, 512 pixels per row, row 256·j plus D bits 8:1.
//! A sampled 3 at positions 248–255 becomes 7.
//!
//! For pen 3 with D bit 9 clear use $420 + 16·j + C bits 11:8. Otherwise
//! replace pen 3 with 0, take t as the low two pen bits, and use
//! $400 + 8·j + 2·t + bit (4·j + t) of C. In dual modes use the following
//! sets of road 1 pens that win against each road 0 pen. All other pairs pick
//! road 0. Priority uses the original pens before colour selection.
//!
//! | Road 0 pen | Mode 1 | Mode 2 |
//! | --- | --- | --- |
//! | 0 | 7 | 0, 7 |
//! | 1 or 2 | 0, 7 | 0, 7 |
//! | 3 | 0, 1, 2, 7 | All |
//! | 7 | None | 7 |
//!
//! ## Tile layers and text \[M250–298]
//!
//! For layer L use text words $740 + L (page selector), $74C + L (horizontal
//! scroll), $748 + L (vertical scroll). Bit 15 of either scroll selects a
//! replacement from text word $7C0 + $20·L horizontally, $78B + $20·L vertically.
//! The source is (clamp + x − horizontal) modulo 1024, (y + vertical) modulo
//! 512. The selector nibbles from least to most significant give page numbers
//! for top left, top right, bottom left, bottom right. Each page contains
//! 64 × 32 row-major 8 × 8 cells. The map entry's bit 15 must be clear. Bit 12
//! selects a bank. The tile number is entry bits 11:0 plus 4096 times the bank
//! value, modulo 8192. Palette base is eight times entry bits 12:6.
//!
//! Text uses 64 cells per row starting at visible column 24, no scroll. Entry
//! bit 15 must be set. Use bank 0 and the low nine tile bits, palette base
//! eight times bits 11:9. Both formats skip tile number zero. Each graphics
//! tile has eight 32-bit rows, high nibble first. Pen zero is transparent.
//! Other pens add to the palette base.
//!
//! ## Sprites \[M300–360]
//!
//! Each line scans 128 ascending entries of eight words numbered from zero.
//! Word 0 bit 15 ends the list. Skip if word 0 intersects $5000 or word 3 bits
//! 13:12 differ from 3. The vertical origin is word 0 low nine bits minus 256.
//! Distance k is y minus origin if word 4 bit 15 is set, origin minus y otherwise.
//! Accept k from zero through word 5 high byte inclusive.
//!
//! Both zoom steps have minimum 64 and use low 11 bits of word 3 vertically
//! and word 4 horizontally. Source bank is word 0 bits 10:9. Pitch is word 2
//! bits 15:9 plus 128 times word 4 bit 12. Start at descriptor word 1's value
//! plus pitch times floor(k × vertical step / 512), modulo 65536 within the
//! bank of 32-bit words. Word 4 bit 14 set reads increasing words high nibble
//! first, clear reads decreasing words low nibble first. Finish each word,
//! including its eighth pen. End the row if its seventh pen was 15 or the
//! destination has crossed the screen boundary in its direction of travel.
//!
//! Word 4 bit 13 set moves right, clear moves left. Start at unsigned word 6
//! minus 190, adding 512 if moving left and word 6 is below 128. Start with
//! horizontal phase zero. A pen emits while phase is below 512, moving one
//! screen position and adding the horizontal step per emission. Subtract 512
//! once per source pen even when it emitted nothing. Clip output to the row.
//! Pens 0 and 15 are transparent. Pen 10 with word 3 bit 14 set marks the
//! underlying colour as shadowed. Other opaque pens give $800 plus 16 times
//! word 5 low seven bits plus the pen.
//!
//! ## Palette and buffer layout \[M362–460]
//!
//! Read BGR555 from the palette with the low 12 bits. For a shadow halve each
//! component by shifting right one and masking with $3DEF. Replace final zero
//! with $0400. In raster order allocate slots 1 through 253 per frame, sharing
//! equal colours. Unused palette words start at zero. Excess colours alias
//! slot 253. Count overflow once per distinct 13-bit source index without an
//! assigned colour, even though H51–56 only describes a colour count.
//!
//! Raw pixels pack left slot high, right slot low. RLE replaces the start of
//! that raw image with words containing run length minus one in the high byte
//! and slot in the low byte. Runs end on a slot change, 256 pixels or end of
//! row. Cap the stream at 35,840 words without raw fallback. Clear the line
//! table, then for RLE record each row's starting word at indices 0–223.
//! Index 224 gives stored word count (35,840 for raw). Index 225 has RLE bit 0,
//! truncation bit 1, checksum present bit 2. Words 226–227 give checksum high
//! then low over exactly the stored count. GO leaves SHOW selection unchanged.
//!
//! ## Timing \[B257–281, M384–417,462–476, G157–168]
//!
//! Busy lasts 20,000 µs after LOAD, 137,600 µs for graphics SUM, 300 µs for
//! a tile page SUM and floor(draw clocks / 50) µs for GO. Use emulated time.
//! The reference produces data immediately and replaces the deadline. It models
//! no hardware queue for commands while busy. Exact queue, bus and read-ahead
//! timings remain unknown. The guide reports 1024 queued words on hardware.
//! A same-buffer read during drawing or accessing mapped banks 16–30 during
//! active rendering is outside the tested protocol.
//!
//! Draw clocks start at 143,360. Add the following across the frame.
//!
//! - Five per foreground road word (40 per single-road line drawn, 80 dual).
//! - Two per map entry (41 per tile layer, 40 text per enabled line), four per
//!   fetched tile row including text. Skip fetches with wrong priority, zero
//!   tile code or starting beyond the right edge.
//! - One per sprite entry scanned including terminator, eight per matching
//!   sprite line. Add the larger of ten times total fetched sprite words or
//!   total sprite nibbles plus visible opaque sprite emissions.
//! - Six per distinct 13-bit source index and two per conflicting colour probe.
//!   For timing, place colours into 512 buckets starting at bits 24:16 of
//!   colour times 40503, advancing one bucket cyclically through conflicts.
//!
//! ## ORDBG recorder \[D13–109, E1351–1360,1459–1472,1535–1544,1621–1634,1674–1675]
//!
//! Use the $3E0000–$3EFFFF local window. Offsets below are relative to its
//! base. Reads of $9246, $98AC and $9F12 unlock it. Only $9000–$9FFF advance
//! or restart the sequence. A repeated first key word retains step 1.
//! Completion records the current millisecond count. Before completion reads
//! fall through. Unlocking leaves recorded information intact.
//!
//! Count every ordinary cart read reaching the recorder and every cart write
//! outside its window even before unlocking. Exclude ORFX-handled and MD+
//! intercepted reads. A mapper register write in $A130F0–$A130FF has a separate
//! count. Register zero records all 16 data bits before the mapper's bit 15
//! test. A reset clears the recorder except its reset tally, which increments
//! by 1 for console reset and 256 for power-on.
//!
//! Reads with offset bit 15 set act as commands and return the resulting
//! status. Other active reads use the low 12 bits. $000–$0FF give registers,
//! $400–$4FF give the 32-entry post ring, $800–$BFF give the 128-entry access
//! ring. Each ring entry is four words, most significant first. Count each
//! active window access before responding, except key reads. Unassigned
//! locations read zero. Register indices below are decimal, multiword values
//! high half first. Time intervals saturate at 65535 units.
//!
//! | Word | Response |
//! | --- | --- |
//! | 0–3 | $4F52, $4442, 1, status |
//! | 4–7 | Emulated ms (32 bits), read count (32 bits) |
//! | 8–15 | Current eight bank numbers |
//! | 16–19 | Last control word, mapper write count, reset tally, write enable |
//! | 20–25 | Write count (32 bits), last physical write address (24 bits in two words), last write data, window access count |
//! | 26–27 | Frame count (32 bits) |
//! | 28–30 | Last, shortest (initially $FFFF), longest frame intervals in 20 µs units |
//! | 31–34 | ms since frame (0 before first), ms since cart activity, stall count, longest stall in ms |
//! | 35–38 | Post count, last post, next post index, next access index |
//! | 41 | Current ms minus key completion ms |
//! | 48–55 | Access counts per 512 KiB window |
//! | 64–79 | Sixteen user words |
//!
//! Status is $A000 with key progress in bits 9:8 and flags frame seen, auto
//! freeze, manual freeze and active in bits 3 through 0 respectively.
//! An ordinary access records the original window number in the top byte
//! with bit 7 set for writes, the mapped 24-bit address and a low 32-bit
//! timestamp of elapsed microseconds times 50. Only this ring pauses when
//! frozen. After a frame, a tracked cart access or recorder read at least
//! two seconds after the last frame begins automatic freeze at that access.
//! Both rings advance their next indices cyclically.
//!
//! - $A000–$A1FF latch address bits 8:1 as the high post byte. $A200–$A3FF
//!   supply the low byte, increment the post count and append the code, low
//!   16 frame bits and 32-bit milliseconds.
//! - $A400 marks a frame, increments its count, updates intervals from the
//!   second marker onward and releases automatic freeze. Each such release
//!   counts one stall timed from when freeze began.
//! - $A402 clears read, write, window, per-bank-window, mapper, frame, stall
//!   and post counts, last post and timing statistics. It clears frame-seen
//!   and automatic freeze, retaining ring pointers, manual freeze and latches.
//! - $A404 freezes manually. $A406 unfreezes manually and resets the access
//!   write pointer.
//! - $B000–$CFFF provide high bytes of the sixteen user words. $D000–$EFFF
//!   commit their low bytes. Each range uses $200 bytes per word with address
//!   bits 8:1 providing the byte.
//!
//! ## Synthetic checks
//!
//! These are arithmetic predictions of the cited model, not hardware results.
//! Use a fresh device per case and unlock ORFX. All values in this section's
//! read sequences are hexadecimal local byte addresses.
//!
//! 1. Read `3D3C00 3BFC6E 3878DC 3BB54A 3891BE`. This is SYNC, empty CHECK
//!    and GO to RLE buffer 1. Disabled video still resolves index zero into
//!    slot 1 with colour $0400. Expect 143366 clocks and busy for 2867 µs.
//!    After idle read `3D3C00 3BBC6C` to show buffer 1. Status word 2 becomes
//!    $00FC and word 5 is 1. Each row gives $FF01 then $3F01. Row 223
//!    starts at word 446. Line table words 224–227 are $01C0, $0005,
//!    $2117 and $20E0.
//! 2. Read `3D3C00 3B1C6E 3878DC 3BF54E 38D5D0 3B79BC 39AA94 3B7B04 39E37A 3BFFDE`.
//!    This selects tile word zero, writes $1234 and $ABCD, checks $EE03 and
//!    count 5, then sums page zero. Expect $1234ABCD and status word 18
//!    equal to 1. Substituting $3B7B06 for $3B7B04 causes one failed unit,
//!    no committed writes and no SUM.
//! 3. Read `3D3C00 3B9C6E 3B9C6E`. This requests LOAD once and counts one
//!    duplicate. Once idle, read `3B9C70` without SYNC. Status word 2 becomes
//!    $06EC and failed units becomes 1. SYNC clears both failure flags.
//! 4. From reset, read `3E9246 3E98AC 3E9F12 3EA024 3EA268`. The two
//!    post bytes produce $1234 at $3E0400. The independent ORFX window is
//!    still locked.
//!
//! # Known unknowns
//!
//! - \[U-0965] — Bus arbitration, FIFO saturation and console timing.
//!   The model has no physical measurement.
//!
//! # References
//!
//! Letters below name pinned files and numbers their inclusive lines.
//!
//! - [E · EverDrive PRO board](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/ares/md/cartridge/board/everdrive-pro.cpp)
//! - [H · ORFX interface](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/ares/md/cartridge/board/orfx/orfx.h)
//! - [B · ORFX bus](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/ares/md/cartridge/board/orfx/orfx_board.h)
//! - [M · ORFX behaviour](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/ares/md/cartridge/board/orfx/orfx_model.inc)
//! - [D · ORDBG recorder](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/ares/md/cartridge/board/ordbg/ordbg_model.h)
//! - [G · CD32X guide](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/README-CD32X.md)
//!
//! \[U-0965]: archived source

mod command;
mod monitor;
mod render;

use command::{Action, Stream};
use monitor::Monitor;
use render::{Picture, Scene};

const ENABLE: [u32; 3] = [0x3d_3e1e, 0x3d_3eb0, 0x3d_3fc2];

#[derive(Default)]
struct Renderer {
    buffers: [Picture; 2],
    visible: usize,
    stream: Stream,
    busy_until: u64,
    draws: u16,
    sum: u32,
    sum_info: u16,
}

pub(super) struct Board {
    active: bool,
    key: usize,
    scene: Scene,
    renderer: Renderer,
    draw_time: u16,
    monitor: Monitor,
    now: u64,
    banks: [u8; 8],
    controls: u8,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            active: false,
            key: 0,
            scene: Scene::default(),
            renderer: Renderer::default(),
            draw_time: 0,
            monitor: Monitor::new(255), // Cart::new immediately asserts reset.
            now: 0,
            banks: super::IDENTITY_MAP,
            controls: 0,
        }
    }
}

impl Board {
    pub(super) fn write(&mut self, offset: u32, data: u16, at_us: u64, banks: [u8; 8]) {
        self.monitor.access(offset, banks, Some(data), at_us);
    }

    pub(super) fn reset(&mut self) {
        self.key = 0;
        self.active = false;
        self.monitor.reset();
    }

    pub(super) fn read(
        &mut self,
        offset: u32,
        ram: &[u8],
        at_us: u64,
        banks: [u8; 8],
        controls: u8,
    ) -> Option<u16> {
        self.now = at_us;
        if (0x3e_0000..=0x3e_ffff).contains(&offset) {
            self.banks = banks;
            self.controls = controls;
            self.monitor.command(low(offset), at_us);
            return self.peek(offset);
        }
        if (0x3d_3e00..=0x3d_3fff).contains(&offset) {
            self.key = advance(self.key, offset, ENABLE);
            if self.key == 3 {
                self.key = 0;
                self.active = true;
                self.renderer = Renderer::default();
                self.scene.clear();
            }
        }
        if !self.active || !(0x38_0000..0x3e_0000).contains(&offset) {
            self.monitor.access(offset, banks, None, at_us);
            return None;
        }
        match offset {
            0x38_0000..=0x3b_ffff => {
                if let Some(action) = self.renderer.stream.submit(offset, &mut self.scene) {
                    self.execute(action, ram);
                }
            }
            0x3d_3c00..=0x3d_3dff => self.renderer.stream.sync(),
            _ => {}
        }
        self.peek(offset)
    }

    fn execute(&mut self, action: Action, ram: &[u8]) {
        let r = &mut self.renderer;
        let duration = match action {
            Action::Show(buffer) => {
                r.visible = buffer;
                return;
            }
            Action::Load => {
                self.scene.load(ram);
                20_000
            }
            Action::Sum(page) => {
                r.sum = self.scene.sum(page);
                r.sum_info =
                    (u16::try_from(page).unwrap() << 11) | (r.sum_info.wrapping_add(1) & 2047);
                if page & 16 == 0 { 300 } else { 137_600 }
            }
            Action::Draw(buffer, rle) => {
                let clocks = r.buffers[buffer].draw(&self.scene, rle);
                r.draws = r.draws.wrapping_add(1);
                self.draw_time = u16::try_from((clocks / 1000) & 0xffff).unwrap();
                clocks / 50
            }
        };
        r.busy_until = self.now.saturating_add(duration);
    }

    pub(super) fn peek(&self, offset: u32) -> Option<u16> {
        if (0x3e_0000..=0x3e_ffff).contains(&offset) {
            return self
                .monitor
                .peek(low(offset), self.now, self.banks, self.controls);
        }
        if !self.active {
            return None;
        }
        let picture = &self.renderer.buffers[self.renderer.visible];
        let index = usize::from(low(offset) >> 1) & 255;
        match offset {
            0x3c_0000..=0x3d_17ff => Some(picture.payload[((offset - 0x3c_0000) / 2) as usize]),
            0x3d_2000..=0x3d_21ff => Some(picture.palette[index]),
            0x3d_2400..=0x3d_25ff => Some(picture.table[index]),
            0x3d_3000..=0x3d_302f => Some(self.status(index)),
            0x38_0000..=0x3d_ffff => Some(0),
            _ => None,
        }
    }

    fn status(&self, index: usize) -> u16 {
        let r = &self.renderer;
        let busy = u16::from(r.busy_until > self.now);
        match index {
            0 => 0x4f52,
            1 => 0x4658,
            2 => 0xec | busy | (u16::try_from(r.visible).unwrap() << 4) | r.stream.status(),
            3 => r.draws,
            4 => self.draw_time,
            5 => r.buffers[r.visible].slots,
            6 => r.buffers[r.visible].overflow,
            7 => r.stream.checks,
            8 => busy << 13,
            11 => r.stream.duplicates,
            12 => r.stream.failures,
            13 => r.stream.accepted,
            16 => low(r.sum >> 16),
            17 => low(r.sum),
            18 => r.sum_info,
            _ => 0,
        }
    }
}

fn low(value: u32) -> u16 {
    u16::try_from(value & 0xffff).unwrap()
}

fn advance(pos: usize, offset: u32, sequence: [u32; 3]) -> usize {
    if sequence[pos] == offset {
        pos + 1
    } else {
        usize::from(offset == sequence[0])
    }
}

#[cfg(test)]
mod tests;
