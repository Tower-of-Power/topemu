// SPDX-License-Identifier: MPL-2.0
//! 16MB-PCB-CD32X RAM cart for 32X CD homebrew boot stacks (emulator-only).
//!
//! # Used in
//!
//! 32X CD (`32xcd`) and standalone 32X cartridge compositions, as an
//! explicit emulator-only board. A boot stack starts from CD and copies a
//! program into cartridge memory; a cartridge can also start first and use
//! a CUE as a soundtrack without booting a disc. The two paths require
//! different boot selects and media bindings. Both profiles here are
//! **emulator-only**: a pass against the fork model means “the code is
//! right” against that model and gives no assurance the board works on
//! hardware \[1] (`README-CD32X.md:275–288`). The general 32X CD composition
//! (boot select, reset fan-out, firmware handoff, synchronization) is in
//! [`super`] (`mod.rs`); the Mega `EverDrive` PRO profile is in
//! `crate::x32::pro`. Every cited row is **single-source** for the named
//! fork implementation unless marked otherwise; fork accounts of console
//! tests are reports only, with no new hardware measurements. Arithmetic
//! and inferences inherit their premises.
//!
//! # Overview
//!
//! Main means the MD 68000. Cart addresses below are offsets in a 4 MiB
//! aperture. Match the CPU address first, then translate through the
//! adapter, then select the page or bank. ADEN, BK and RV are respectively
//! D0 at `$A15100`, D1–D0 at `$A15104` and D0 at `$A15106` \[1]
//! (`m32x/io-external.cpp:176–213`, `board/mega-32x.cpp:49–93`,
//! `board/ram-cart.cpp:57–65`, `board/everdrive-pro.cpp:1351–1360`).
//!
//! # Register / port map
//!
//! ```text
//! PCB window 0  $000000-$1FFFFF  Main $400000-$5FFFFF  page port $A130F0
//! PCB window 1  $200000-$3FFFFF  Main $600000-$7FFFFF  page port $A130F2
//! ADEN          D0 at $A15100    BK: D1-D0 at $A15104
//! RV            D0 at $A15106    SH CART: word bit 8 at $20004000
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Disc first.** A PCB or PRO slot without a launcher leaves `CART_IN`
//!    released. SH CART reads 1 even though storage is present. Main boots
//!    CD at `$000000–$3FFFFF`; the SH boot ROMs follow the firmware handoff
//!    in [`super`]. Main selects the cart at `$400000–$7FFFFF`, including
//!    the first 256 bytes; there is no 32X vector overlay at `$400000`
//!    \[1][2] (`mega-cd-32x.cpp:48–66`, `cartridge.cpp:14–29`,
//!    `cartridge.hpp:10–12`, `m32x/io-internal.cpp:4–23`,
//!    `bus/inline.hpp:3–29,73–94`, `mega-32x.cpp:5–17,49–93`,
//!    `README-CD32X.md:279–283`).
//!
//!    ```text
//!    ADEN RV  Main $400000-$7FFFFF          Main high windows  Main writes to
//!    0    -   read/write                    neither            $A13000-$A130FF
//!    1    0   incoming bus data, discarded  enabled            delivered: NO
//!    1    1   read/write                    neither            delivered: YES
//!    ```
//!
//!    Table evidence \[1]: `cpu/bus.cpp:1–10`,
//!    `bus/inline.hpp:15–39,50–54,85–104,115–120`,
//!    `cartridge/cartridge.cpp:87–101`, `mega-32x.cpp:49–112`,
//!    `m32x/bus-external.cpp:1–35,37–79`. **The enabled 32X blocks both
//!    boards' mapper writes at RV=0**; the adapter still receives its own
//!    I/O writes, and child I/O **reads** lack this RV gate. Enabled high
//!    windows give Main read access to cart offsets `$000000–$07FFFF` at
//!    `$880000–$8FFFFF` and read/write access to the 1 MiB quarter selected
//!    by BK at `$900000–$9FFFFF`. BK selects within the current map; it
//!    cannot itself select a physical page beyond 4 MiB.
//! 2. **Cartridge first.** With `CART_IN` asserted, Main selects the cart
//!    low. ADEN=0 passes accesses through. ADEN=1 reserves `$00–$FF` for
//!    the adapter and gates the rest on RV as above. With RV=1 direct Main
//!    writes at `$000100–$07FFFF` bypass storage except
//!    `$03F7F6–$03F7FF`; the MD+ port can still see word cycles (see
//!    `crate::x32::pro::music`). To write other window-0 storage, map its
//!    bank into another window. With CD attached at `$400000–$7FFFFF`, the
//!    fork ANDs CD and cart reads there when ADEN=RV=1; writes there still
//!    target CD. This contention rule differs from ordinary Mode 1 in
//!    [`super`] \[1][2] (`bus/inline.hpp:3–30,73–94`, `mega-32x.cpp:49–93`,
//!    `everdrive-pro.cpp:1521–1523`, `README-CD32X.md:54–61,141`).
//! 3. **Both SH-2s.** Cached `$02000000` and cache-through `$22000000`
//!    reach the same read-only cart map. The internal select extends
//!    through `$03FFFFFF` after stripping the area bits, repeating the low
//!    22 bits. Neither board accepts SH stores \[1]
//!    (`sh7604/bus.cpp:1–14,36–52,73–89`, `m32x/sh7604.cpp:146–186`,
//!    `m32x/bus-internal.cpp:39–65,101–142`, `ram-cart.cpp:57–65`,
//!    `everdrive-pro.cpp:1351–1357`).
//! 4. **SH-2 reads across RV changes.** Test RV at entry to **each external
//!    16-bit read**. A long reads the high word first, then the low word two
//!    bytes later. A cache hit skips this test. A line fill reads eight
//!    words in ascending order, each with its own test, then charges the
//!    fill cost \[1] (`sh7604.cpp:146–165`, `bus-internal.cpp:39–65`,
//!    `cache.cpp:1–37`).
//!    - **RV=0, either board.** Charge the normal read, then consult the
//!      board; an RV rise during that charge cannot switch this word to a
//!      wait or an invalid response. The next word sees the new RV \[1]
//!      (`bus-internal.cpp:39–65,336–350`).
//!    - **RV=1, 16MB-PCB-CD32X.** Wait one SH clock at a time and retest
//!      until clear, then take the normal path. In the interpreter the retry
//!      uses the ordinary Main sync countdown (50 SH clocks per reload); in
//!      the recompiler each retry forces a Main sync check \[1][2]
//!      (`bus-internal.cpp:6–12,39–65`, `sh7604.cpp:58–102,136–144`,
//!      `thread.cpp:83–95`, `mega-32x.cpp:5–10,38`, `board.hpp:24–26`,
//!      `ram-cart.cpp:21–98`, `README-CD32X.md:281`).
//!    - **RV=1, Mega `EverDrive` PRO only.** Fix the word at entry, charge two
//!      SH clocks and return it even if RV falls during the delay; skip the
//!      normal charge and board read, including the PRO overlap bookkeeping
//!      (`crate::x32::pro`). A long spanning a transition can therefore
//!      contain one normal and one invalid word in either order \[1]
//!      (`bus-internal.cpp:6–12,39–65`, `mega-32x.cpp:5–10,38`,
//!      `everdrive-pro.cpp:1332,1509–1518`). Tower returns `$FFFF` (byte
//!      reads `$FF`) as the invalid word instead of the fork's scheduler-hash
//!      word: the fork value is an artifact of its scheduler (bits 63–48 of
//!      `$9E3779B97F4A7C15 × (τ XOR (A × 2²¹))`, τ the requesting SH-2's
//!      scheduler clock at entry, A the even byte address after removing
//!      the top three area bits before mirroring/translation), cannot be
//!      reproduced without copying the reference scheduler, and software
//!      depending on the hash is out of scope \[1]
//!      (`bus-internal.cpp:39–47`, `sh7604.cpp:146–165`, `thread.cpp:25–29`,
//!      `sh7604/bus.cpp:1–14,36–52,73–89`; τ counts scheduler units with
//!      one SH cycle adding `K = floor((2⁶³ − 1)/f)`, f = 3/7 of the regional
//!      master frequency in whole Hz — K = 400,818,136,502 NTSC or
//!      404,507,816,639 PAL — seeds from registration IDs, and rebasing by
//!      the minimum clocked thread at each scheduler exit including frame
//!      exit; `ares.hpp:66–68`, `system.cpp:122–133,188–203`,
//!      `cartridge.cpp:73–85`, `m32x.cpp:76–84`, `thread.hpp:3–4`,
//!      `vdp.cpp:121`, `sh7604.cpp:68–94`, `thread.cpp:35–38,48–57,72–74`,
//!      `scheduler.cpp:16–31,43–62,102–108`). Recompute on every read; for
//!      adjacent interpreter beats with no other steps or rebase the second
//!      samples τ + 2K after an invalid first word, while in the recompiler
//!      two reads can sample the same τ. Equal A and τ always yield the
//!      same word; use interpreter traces for comparison \[1][2]
//!      (`README-CD32X.md:66–73`, `bus-internal.cpp:39–47`,
//!      `sh7604.cpp:52–90`, `thread.cpp:72–74`). Fork example: from τ=1
//!      NTSC with RV held high, a cache-through long at `$22000000` gives
//!      `$3D3C` then `$EE9F` at τ=801,636,273,005; repeating the first
//!      address at that later τ gives `$8040`. Tower tests assert the
//!      delay, the mixing and the `$FFFF` value, not the fork's hash.
//! 5. **Tower PCB check** (single-source, reference 861) \[3]: both Tower
//!    paths wait for release and return mapped data; neither uses the PRO
//!    response. Play tests each word and resets its Main countdown on each
//!    retry, unlike the fork's interpreter, but Main already waits at the
//!    outer boundary. Exact also tests RV per 16-bit word: if RV rises
//!    between the two words of a long read, only the second word waits.
//!    Exact schedules each effect eight SH clocks after its aligned select,
//!    so a long takes about 16 SH clocks without an RV stall; Play and the
//!    fork with timing overrides off charge six clocks per normal word, or
//!    12 per long \[1][3] (`bus-internal.cpp:56–64,144–154,336–350`,
//!    `m32x.hpp:277–282,298–301`). Physical RV behaviour remains U-0820.
//! 6. **PCB paging.** Each window keeps the low 21 address bits within the
//!    selected 2 MiB page; the two windows can alias the same bytes. Reset
//!    restores the first 4 MiB view (window 0 → page 0, window 1 → page 1)
//!    and preserves SRAM \[1] (`ram-cart.cpp:29–46,57–97`,
//!    `system.cpp:80,188–195`, `mega-32x.cpp:123–129`). An **admitted**
//!    even-byte or word write with the upper lane selected sets the page
//!    from D10–D8 (byte bits 2–0); ignore lower-only writes. Within
//!    `$A130xx`, A2 must be zero and A1 selects the window, so
//!    `$A13000/$A13002` are aliases and `$A130F4/$A130F6` do nothing. The
//!    latch has no readback \[1] (`ram-cart.cpp:75–86`,
//!    `m68000/memory.cpp:33–45`). At 16 MiB all eight pages are distinct;
//!    at 8 MiB only D9–D8 count, so pages 4–7 repeat 0–3; the 4 MiB cart
//!    ignores paging; unsupported size settings fall back to 4 MiB in the
//!    fork \[1] (`ram-cart.cpp:29–38,57–61,79–92`). **README divergence:**
//!    `README-CD32X.md:286–288` describes writes with either RV — this holds
//!    at the latch and with ADEN clear, but `mega-32x.cpp:101–112` filters
//!    the whole /TIME range before `ram-cart.cpp:79–86` with ADEN set, with
//!    no PCB exception; use the note-1 table for end-to-end tests.
//! 7. **PCB SRAM.** SRAM is 16-bit; write the selected byte lanes
//!    independently. The hard lock blocks both data strobes, leaving reads
//!    and page changes available \[1] (`ram-cart.cpp:64–86`). A save state
//!    contains **all SRAM and both page latches**; size and protection come
//!    from the mounted configuration \[1] (`ram-cart.cpp:29–38,88–97`,
//!    `mega-32x.cpp:123–129`, `serialization.cpp:38–45`,
//!    `cartridge/serialization.cpp:1–4`).
//! 8. **Shared battery files (fork).** Nine numbered 16 MiB carts **per
//!    type** (`RAM Cart 16 MB-<n>.ram`, `EverDrive PRO 16 MB-<n>.ram`), each
//!    file following the slot across discs; Windows defaults to `Systems/`
//!    beside the program with a configurable home, other platforms use the
//!    media home; out-of-range selection falls back to 1; only a missing PCB
//!    slot 1 inherits the old unnumbered file \[1][2]
//!    (`mega-cd-32x.cpp:21–61`, `README-CD32X.md:15–19,27–32,43`,
//!    `options.cpp:108–131,185–196`). A missing slot starts filled with
//!    `$FF`; existing bytes replace the prefix up to capacity; the desktop
//!    saves the entire image on save/unload; PCB words are stored high byte
//!    first; the file carries no page selection; write protection applies
//!    to guest storage writes without suppressing the save operation \[1][2]
//!    (`mega-cd-32x.cpp:80–105,239–258`, `ram-cart.cpp:29–55,68–73`,
//!    `vfs/file.hpp:38–42,64–66`). **Create** writes an all-`$FF` cart
//!    (replacing an existing one after confirmation is how the fork clears
//!    it), refuses creation during a Mega CD 32X session, and its separate
//!    **Clear** control forgets the launcher path only; changes apply at
//!    next load \[1][2] (`options.cpp:129–158,174–180`). Keep this storage
//!    separate from regional BRAM and the CD backup cart (see [`super`] §8).
//!    Tower's nine numbered batteries live in the Saves folder; a mounted
//!    file holds an exclusive lock on its sibling `.ram.lock`, which remains
//!    between sessions; Tower coalesces guest changes by 4 KiB page, waits
//!    three seconds before an automatic flush, and flushes immediately on
//!    hold, explicit save and unload; the I/O worker applies pages to its
//!    image and atomically replaces the whole battery file (project policy).
//! 9. **Tests (single-source, fork).** Stamp both page ends: write byte 7 to
//!    F0 and word `$0601` to F2 in each ADEN/RV row; when admitted expect
//!    pages 7/6 at 16 MiB, 3/2 at 8 MiB and 0/1 at 4 MiB. Check the aliases,
//!    odd-byte rejection, lock with paging, same-page aliasing and both high
//!    windows. Hold an uncached read on each SH, release RV and compare with
//!    Main's last write; attempt SH stores. Save with non-default pages and
//!    data outside both visible windows; contrast reset, snapshot restore
//!    and cold reload. Switch discs in one slot, then slots with one disc;
//!    check cancellation and isolation from BRAM and PRO files.
//!
//! # Known unknowns
//!
//! - [U-0820] — Physical PCB latch delivery and RV edges.
//! - [U-0821] — PRO byte lanes, C, window 0 and contention
//!   (`crate::x32::pro`).
//! - [U-0800] — Combined pin-level select priority (see [`super`]).
//!
//! # References
//!
//! 1. `MicroNut99`, [ares_android at 9a7010074fad](https://github.com/MicroNut99/ares_android/tree/9a7010074fadf85f4297e5fb06b016402beb278e)
//!    (F), default settings without diagnostic overrides. `mega-32x.cpp` (X),
//!    `ram-cart.cpp` (P), `everdrive-pro.cpp` (E), `mdp.hpp` (M) and
//!    `edio.hpp` (I) are under `cartridge/board/`; `bus-internal.cpp` (B) and
//!    `sh7604.cpp` (S) under `m32x/`; paths start at `ares/md/` unless
//!    prefixed `/` for the repository root.
//! 2. `MicroNut99`, [`README-CD32X.md` at 9a7010074fad](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/README-CD32X.md)
//!    (R), line numbers.
//! 3. Tower of Power at `e93a1ff85a6e910c04ff0369644759b294ee16ff`, paths from
//!    repository root (single-source): `crates/top-core/src/x32cd/driver.rs:23–42,65–92`,
//!    `crates/top-core/src/x32/cooperative.rs:65–76,370–410`,
//!    `crates/top-core/src/x32/pair/direct.rs:86–98,133–139`,
//!    `crates/top-sh7604/src/play.rs:82–85,159–176,560–629`,
//!    `crates/top-sh7604/src/master.rs:1578–1610,1669–1681`,
//!    `crates/top-core/src/x32/driver.rs:1834–1847,1922–1925,1944–1953,2001–2010,2071–2092`,
//!    `crates/top-core/src/x32/pair.rs:41,3257–3267`,
//!    `crates/top-core/src/x32/mod.rs:1672–1674`,
//!    `crates/top-core/src/md/machine.rs:2766–2779,2854–2857`, and this file
//!    at `108–117` in that revision.
//!
//! [U-0820]: archived source
//! [U-0821]: archived source
//! [U-0800]: archived source

use alloc::collections::BTreeSet;
use top_bus::{CycleReq, Size};
use top_state::{MemBlock, MemClass, MemId, PAGE};

const PAGE_LEN: usize = 0x20_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcbCapacity {
    Mib4,
    Mib8,
    Mib16,
}

impl PcbCapacity {
    #[must_use]
    pub const fn mib(self) -> u8 {
        match self {
            Self::Mib4 => 4,
            Self::Mib8 => 8,
            Self::Mib16 => 16,
        }
    }

    #[must_use]
    pub const fn len_bytes(self) -> usize {
        self.mib() as usize * 1024 * 1024
    }

    const fn page_mask(self) -> u8 {
        self.mib() / 2 - 1
    }
}

/// Mounted configuration of the non-bootable 16MB-PCB-CD32X board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcbConfig {
    pub capacity: PcbCapacity,
    pub slot: PcbSlot,
    pub write_protected: bool,
}

impl PcbConfig {
    pub(super) const fn valid_pages(self, pages: [u8; 2]) -> bool {
        if matches!(self.capacity, PcbCapacity::Mib4) {
            pages[0] == 0 && pages[1] == 1
        } else {
            pages[0] <= self.capacity.page_mask() && pages[1] <= self.capacity.page_mask()
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcbSlot(u8);

impl PcbSlot {
    pub const FIRST: Self = Self(1);

    #[must_use]
    pub const fn new(number: u8) -> Option<Self> {
        if number >= 1 && number <= 9 {
            Some(Self(number))
        } else {
            None
        }
    }

    #[must_use]
    pub const fn number(self) -> u8 {
        self.0
    }
}

pub(crate) struct PcbRamCart {
    pub(crate) sram: MemBlock,
    pub(crate) pages: [u8; 2],
    config: PcbConfig,
    // Host persistence notice. Snapshot loads do not raise it.
    pub(crate) written_pages: BTreeSet<usize>,
}

impl PcbRamCart {
    pub(crate) const RESET_PAGES: [u8; 2] = [0, 1];

    pub(crate) fn new(config: PcbConfig, bytes: &[u8]) -> Self {
        let len = config.capacity.len_bytes();
        let mut sram = MemBlock::new(
            MemId {
                path: *b"xpcb",
                key: 1,
            },
            MemClass::Durable,
            len,
        );
        let prefix = len.min(bytes.len());
        assert!(sram.write(0, &bytes[..prefix]));
        assert!(sram.fill(prefix, len - prefix, 0xff));
        Self {
            sram,
            pages: Self::RESET_PAGES,
            config,
            written_pages: BTreeSet::new(),
        }
    }

    const fn index(&self, offset: u32) -> usize {
        let window = (offset as usize / PAGE_LEN) & 1;
        self.pages[window] as usize * PAGE_LEN + (offset as usize & (PAGE_LEN - 1))
    }

    pub(crate) fn read(&self, offset: u32, size: Size) -> u32 {
        (0..size as u32).fold(0, |data, byte| {
            (data << 8) | u32::from(self.sram.bytes()[self.index(offset + byte)])
        })
    }

    // The adapter and /TIME decoder have already admitted the write.
    pub(crate) fn write(&mut self, req: &CycleReq, address: u32, offset: Option<u32>) {
        let [_, _, high, low] = req.data.to_be_bytes();
        if let Some(offset) = offset {
            if self.config.write_protected {
                return;
            }
            let index = self.index(offset);
            let bytes: &[u8] = match req.size {
                Size::Byte => core::slice::from_ref(&low),
                Size::Word => &[high, low],
                Size::Long => unreachable!("Main drives a 16-bit bus"),
            };
            if &self.sram.bytes()[index..index + bytes.len()] != bytes {
                assert!(self.sram.write(index, bytes));
                self.written_pages.insert(index / PAGE);
            }
        } else if self.config.capacity != PcbCapacity::Mib4 && req.strobes().0 && address & 4 == 0 {
            self.pages[((address >> 1) & 1) as usize] =
                (if req.size == Size::Byte { low } else { high })
                    & self.config.capacity.page_mask();
        }
    }
}

impl crate::System<super::S32xCd> {
    /// Live PCB battery bytes.
    #[must_use]
    pub fn x32cd_pcb_battery(&self) -> Option<&[u8]> {
        let cart = self.machine.sys.md.pcb_ram_cart()?;
        Some(cart.sram.bytes())
    }

    /// Live Mega `EverDrive` PRO battery bytes.
    #[must_use]
    pub fn x32cd_pro_battery(&self) -> Option<&[u8]> {
        self.machine
            .sys
            .md
            .pro()
            .map(crate::x32::pro::Cart::battery)
    }

    /// Drain dirty pages in the mounted PRO battery span.
    pub fn take_x32cd_pro_writes(&mut self) -> BTreeSet<usize> {
        self.machine
            .sys
            .md
            .pro_mut()
            .map(crate::x32::pro::Cart::take_written)
            .unwrap_or_default()
    }

    /// Drain physical 4 KiB pages written by the guest since the last drain.
    /// Snapshot restoration itself is never reported as a battery write.
    pub fn take_x32cd_pcb_writes(&mut self) -> BTreeSet<usize> {
        self.machine
            .sys
            .md
            .pcb_ram_cart_mut()
            .map(|cart| core::mem::take(&mut cart.written_pages))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use top_bus::CycleKind;
    use top_state::Stateful;

    fn config(capacity: PcbCapacity, write_protected: bool) -> PcbConfig {
        PcbConfig {
            capacity,
            slot: PcbSlot::FIRST,
            write_protected,
        }
    }

    fn write(cart: &mut PcbRamCart, addr: u32, size: Size, data: u32, offset: Option<u32>) {
        cart.write(
            &CycleReq {
                addr,
                size,
                kind: CycleKind::Write,
                data,
                ..CycleReq::default()
            },
            addr,
            offset,
        );
    }

    // Single-source F, crates/top-core/src/x32cd/ram_cart.rs.
    #[test]
    fn pcb_mirrors_page_selects_and_keeps_write_protection_off_the_latches() {
        for (capacity, pages) in [
            (PcbCapacity::Mib4, [0, 1]),
            (PcbCapacity::Mib8, [3, 2]),
            (PcbCapacity::Mib16, [7, 6]),
        ] {
            let mut cart = PcbRamCart::new(config(capacity, true), &[0xc9]);
            assert_eq!(cart.read(0, Size::Word), 0xc9ff);
            assert_eq!(cart.pages, [0, 1]);
            for page in 0..=capacity.page_mask() {
                let base = usize::from(page) * PAGE_LEN;
                assert!(cart.sram.set16(base, u16::from(page)));
                assert!(
                    cart.sram
                        .set16(base + PAGE_LEN - 2, 0x7f00 | u16::from(page))
                );
            }
            write(&mut cart, 0xa1_30f0, Size::Byte, 7, None);
            write(&mut cart, 0xa1_30f2, Size::Word, 0x0601, None);
            for ignored in [0xa1_30f1, 0xa1_30f3, 0xa1_30f4, 0xa1_30f6] {
                write(&mut cart, ignored, Size::Byte, 0, None);
            }
            assert_eq!(cart.pages, pages);
            for (window, page) in [0, 0x20_0000].into_iter().zip(pages) {
                for (offset, marker) in [(0, 0), (0x1f_fffe, 0x7f00)] {
                    let addr = window + offset;
                    let original = marker | u32::from(page);
                    assert_eq!(cart.read(addr, Size::Word), original);
                    write(&mut cart, addr, Size::Word, 0xaabb, Some(addr));
                    write(&mut cart, addr + 1, Size::Byte, 0xcc, Some(addr + 1));
                    assert_eq!(cart.read(addr, Size::Word), original);
                }
            }
            assert!(cart.written_pages.is_empty());
            write(&mut cart, 0xa1_3000, Size::Byte, 2, None);
            write(&mut cart, 0xa1_3002, Size::Word, 0x0207, None);
            if capacity != PcbCapacity::Mib4 {
                assert_eq!(cart.pages, [2, 2]);
                assert_eq!(cart.read(0, Size::Word), cart.read(0x20_0000, Size::Word));
            }
        }
        let mut cart = PcbRamCart::new(config(PcbCapacity::Mib4, false), &[0xab, 0xcd]);
        write(&mut cart, 0, Size::Byte, 0x12, Some(0));
        assert_eq!(cart.read(0, Size::Word), 0x12cd);
        write(&mut cart, 1, Size::Byte, 0x34, Some(1));
        assert_eq!(cart.read(0, Size::Word), 0x1234);
    }

    #[test]
    fn pcb_restores_sram_and_pages_in_all_three_state_formats() {
        use crate::x32cd::{
            Boot, Machine, Profile, S32xCd,
            tests::{build, power},
        };

        let build_pcb = |pcb| {
            let mut params = power(Boot::Disc, Profile::Play);
            params.pcb = Some((pcb, Box::default()));
            build(params).unwrap()
        };
        let pcb = config(PcbCapacity::Mib8, false);
        let mut system = build_pcb(pcb);
        let mut other = build_pcb(pcb);
        let cart = system.machine.sys.md.pcb_ram_cart_mut().unwrap();
        cart.pages = [3, 2];
        assert!(cart.sram.set16(0x20_0200, 0x42c9)); // outside both mapped windows
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        let mut scratch = system.state_scratch();
        let mut positional = alloc::vec![0; system.x32cd_positional_len()];
        system.encode_x32cd(&mut positional, &mut scratch).unwrap();
        let mut tools = system.x32cd_file_tools(0).unwrap();
        let mut file = alloc::vec![0; tools.size_bound()];
        let len = system.save_x32cd_file(&mut file, &mut tools).unwrap();

        let check = |system: &crate::System<S32xCd>| {
            let cart = system.machine.sys.md.pcb_ram_cart().unwrap();
            assert_eq!(cart.pages, [3, 2]);
            assert_eq!(&cart.sram.bytes()[0x20_0200..0x20_0202], &[0x42, 0xc9]);
            assert!(cart.written_pages.is_empty());
        };
        other.load_x32cd_file(&file[..len], &mut tools).unwrap();
        check(&other);
        other.decode_x32cd(&positional, &mut scratch).unwrap();
        check(&other);
        let cart = system.machine.sys.md.pcb_ram_cart_mut().unwrap();
        cart.pages = [0, 1];
        assert!(cart.sram.set16(0x20_0200, 0));
        system.load(&mut slot).unwrap();
        check(&system);

        let machine = &system.machine.sys;
        let mut scalars = <S32xCd as crate::Composition>::scalar_seed(machine);
        scalars.pcb_pages = Some([3, 4]);
        assert_eq!(
            Machine::validate(&scalars, machine.config()),
            Err(top_state::StateError::InvalidScalar)
        );
        for different in [
            PcbConfig {
                slot: PcbSlot::new(2).unwrap(),
                ..pcb
            },
            PcbConfig {
                write_protected: true,
                ..pcb
            },
            PcbConfig {
                capacity: PcbCapacity::Mib4,
                ..pcb
            },
        ] {
            let mut incompatible = build_pcb(different);
            let mut tools = incompatible.x32cd_file_tools(0).unwrap();
            assert!(
                incompatible
                    .load_x32cd_file(&file[..len], &mut tools)
                    .is_err()
            );
            assert_eq!(
                incompatible.machine.sys.md.pcb_ram_cart().unwrap().pages,
                [0, 1]
            );
        }
    }
}
