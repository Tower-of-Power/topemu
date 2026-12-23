// SPDX-License-Identifier: MPL-2.0
//! CartFX-HUR v4 compositor, Mega `EverDrive` PRO.
//!
//! # Used in
//!
//! 32X and 32X CD Mode 1 on the Mega `EverDrive` PRO, Hurrican v4 T5 RBF.
//!
//! # Overview
//!
//! SH-2 reads in the last two logical 64 KiB windows address a picture and
//! a packet port respectively. Commands composite indexed pixels from
//! physical PSRAM into private double-buffered SRAM.
//!
//! Research only, 2026-12-15. All behavior and derived test vectors below have
//! **single-source** confidence. Ares embeds the companion project's model, so
//! the two repositories are one lineage. Bracketed letters identify pinned
//! sources and the numbers are source lines. No guest program hash is required.
//!
//! # Register / port map
//!
//! B1–5, A116–123, D94–113. Model `cartfx-hur`, Hurrican v4 T5 RBF
//! SHA-256 `8846413096d9f4d7bf2d3fa95232a888b75a3b04055da33cd00ace526715196e`.
//! The corresponding owner kit RBF SHA-1 is
//! `33865ba23e4f9ee66b41ffd5c9bedf7432dace65` (local observation).
//! The [ares test report](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/README-CD32X.md#L552-L560)
//! identifies the same bitstream by MD5 in Hurrican GB14 through GB58.
//! The EDCD launcher uses the SSF mapper alongside a compositor. The 68000 can
//! load data into cart PSRAM while the compositor is idle.
//!
//! A867–886, 916–945, 1252–1257, 1500–1503, 1566–1571, 1671,
//! C5–15, 252–275, H9–29, 185–187, R84–96, 142–160.
//! Use the SH-2 cartridge **read** address modulo 4 MiB before mapper
//! translation. Each external 16-bit read is a transaction. Longword reads
//! visit two ascending word addresses. CPU stores and 68000 reads follow
//! the ordinary mapper in ares. PSRAM accesses by the engine use physical
//! byte addresses modulo 16 MiB. A PSRAM word read aligns down and fetches
//! big-endian. The engine has 262144 private 16-bit SRAM words, addressed
//! modulo that count. At startup ares fills word i with the low 16 bits of
//! 40503 × i + 23130 as a deterministic stand-in for unknown initial contents.
//! Reset leaves this memory intact but disables the engine, clears its state
//! and queue, selects picture 0 and sets a 20 × 22 cell field.
//!
//! | Logical cartridge byte offset | Result |
//! |---|---|
//! | 3E0000–3EFFFF active | Word from SRAM at 8000 hex × shown buffer plus half the offset within this 64 KiB window, rounded down |
//! | 3F0000–3FFFFF | Word selector w = bits 15–1 of the address. Used for key, command, status or counter |
//! | All other addresses or unclaimed reads | Normal PRO mapper |
//!
//! While off, three consecutive command selectors 4346, 5848, 0C01 hex
//! enable the device. Only reads in the command range count. A mismatch
//! restarts with one match if it is 4346, otherwise none. The mapper answers
//! the first two reads. The third returns status immediately. Activation
//! clears the partial command and queue. OFF preserves the configured state.
//!
//! # Behaviour and quirks
//!
//! ## Commands
//!
//! H23–56, 103–138, C17–38, 170–267. With the device active, selectors
//! 4000–7FFF hex begin a packet, replacing any incomplete packet. Bits
//! 13–10 are the decimal opcode below and bits 9–0 are parameter F. Each
//! following argument is a selector 2000–3FFF hex carrying its low 13 bits.
//! An isolated argument or undefined opcode sets error. A packet takes effect
//! on its last word. Pairs P and S in the table each consume two arguments,
//! high then low in base 8192, truncated to 24 PSRAM byte bits or 18 SRAM
//! word bits respectively. Single values are unsigned unless noted.
//!
//! | Opcode | Total words | F | Remaining arguments in order and effect |
//! |---|---:|---|---|
//! | 1 Begin | 1 | bit 0 requests all cells | Clear sprite list, cell marks and error. Keep layers, setup and memory |
//! | 2 Sprite | 9 | bits 0/1 mirror X/Y, bit 2 blends | signed 13-bit x, y, 9-bit width, height, byte stride, P image, 8-bit palette offset |
//! | 3 Layer | 11 | layer flags below | P pixels, width, height, palette offset in bits 7–0 plus break mask enable in bit 8, 6-bit tile side, P or S map, scroll x, scroll y |
//! | 4 Scroll | 3 | layer in low two bits | Replace scroll x and y |
//! | 5 Cells | 3 | cell row | OR columns 0–12 from first value and 13–20 from second value's low byte. Ignore rows ≥24 |
//! | 6 Poke | 5 | ignored | S destination, high byte, low byte. Write one word |
//! | 7 Upload | 6 | ignored | P even-aligned source, S destination, count of consecutive words to copy |
//! | 8 Shade table | 3 | ignored | P source of 4096 bytes copied into private lookup storage |
//! | 9 Setup | 7 | ignored | columns clamped to 1–21, rows to 1–24, P blend table, S break mask base |
//! | 10 Show | 1 | bit 0 | Choose displayed buffer |
//! | 11 Go | 1 | ignored | Compose into the other buffer. Keep current display |
//! | 15 Off | 1 | ignored | Disable, clear key progress, return C100 hex on immediate execution |
//!
//! ## Composition
//!
//! C40–74, 107–180, 186–238, H57–71, 185–187. A cell spans 16 × 8 pixels.
//! Scan marked cells in row order within the configured field, or every cell
//! when requested by Begin. For each, start with index zero and paint enabled
//! background layers 0–3, then sprites in submission order, then foreground
//! layers 0–3. Commit each whole cell to the hidden buffer, most significant
//! pixel first in each word. Line stride is 16 × columns bytes. Unselected
//! cells retain their previous data. Write 24 rows of two words at byte
//! offset FC00 hex of that buffer. Each row describes exactly the selected
//! cells, low 16 columns in the first word and the remaining five in the low
//! bits of the second, increasing from bit zero. Rows outside the field are
//! zero. Begin controls when accumulated marks and sprite entries are cleared.
//!
//! **Layers.** F bits 1–0 select layer, 2 enables, 3 selects tiled layout,
//! 4 foreground, 5 opaque background zero, 6 packed 4-bit pixels, 7 map in
//! SRAM, 8 shade, 9 interpret tile entry bit 12 as horizontal flip.
//! Add scroll to picture coordinates then wrap independently at the pixel
//! dimensions. Zero width, height or required tile side contributes nothing.
//! In bitmap mode the pixel index is row × width + column. In tile mode
//! width and height count tiles of side t. For wrapped pixel X,Y the tile
//! ordinal is floor(Y/t) × width + floor(X/t). Read entry e at map base
//! plus this ordinal in SRAM words or twice it in PSRAM bytes. Skip tile
//! number zero (low 12 bits of e), even on opaque layers. When break masking
//! is enabled skip ordinal k if bit k mod 16 of SRAM word break base +
//! floor(k/16) is set. Within the tile use u = X mod t and v = Y mod t.
//! When both flip flags hold, replace u by t − 1 − u. Pixel index is tile
//! number × t² + v × t + u.
//!
//! Fetch the byte at pixel base plus index or, for packed graphics, the
//! byte at base plus floor(index/2) with even index in the high nibble.
//! Source zero skips painting unless opaque background. Add palette offset
//! modulo 256. For shaded tiles replace the result with shade-table byte at
//! 256 × floor(e/4096) plus that result. Bit 12 participates in light even
//! when it also flips the tile.
//!
//! **Sprites.** Up to 256 per Begin. Past capacity set error and drop.
//! Ignore zero-sized entries. Otherwise count even off-screen sprites and
//! mark every cell touched by the clipped rectangle including transparent
//! pixels. For each covered destination, subtract the origin to get local
//! coordinates. Mirror selected axes within width or height. Fetch one byte
//! at image base + local row × stride + local column. Skip raw zero.
//! Add the offset modulo 256 to obtain c. Normal drawing writes c. Blend
//! writes the PSRAM byte at blend base + 256 × c + previous pixel.
//!
//! ## Status and time
//!
//! A840–857, 889–945, C157–168, H73–82, R106–160, 541–544, 582–592,
//! 631, 753–754. Once enabled, selector zero and selectors 16–8191 decimal
//! are status polls. Command reads return status after acceptance. The high
//! byte is C1 hex. Low bits are 0 busy (outstanding deadline or queued
//! words), 1 FIFO occupancy ≥768, 2 shown buffer, 3 error. All other bits
//! are zero. Selectors 1–15 instead read a 16-bit counter without feeding
//! the packet parser.
//!
//! | Selector (decimal) | Observable value |
//! |---|---|
//! | 1, 2, 3 | GO count modulo 65536, cells composed by latest GO, sprite count in that frame |
//! | 4 | Latest GO clocks divided by 64, rounded down, saturated at 65535 |
//! | 5, 6 | PSRAM, SRAM retries respectively. Zero in ares |
//! | 7 | Number of words dropped at FIFO capacity, modulo 65536. Ares does not separately set error on overflow |
//! | 8, 9 | 0C01 hex, 5 |
//! | 10–14 | Ares gives zero. RTL gives revision 4, accepted words, orphan arguments, current queue depth, internal status respectively |
//! | 15 | Zero |
//!
//! RTL selector 14 carries state in bits 15–9, then four zero bits, then
//! executing, memory active, full, enabled and error from bit 4 down to 0.
//! The actual RTL samples three stable read addresses on successive 50 MHz
//! edges, with a new transaction on release or change of word address (R84–96).
//! The reference emulator models individual bus reads.
//!
//! **Ares timing estimate** (A847–857, 867–876, 889–943, 1566–1571,
//! C76–168). Effects occur at command execution. Upload occupies the
//! engine for 125 emulated ns per word. Go occupies it for 20 ns per
//! estimated clock. While busy, append command and argument words to a
//! 1024-word FIFO, dropping excess words. Status and counter reads bypass
//! the FIFO. Before window accesses and 68000 writes to the cart, retire
//! elapsed work. Queued packets execute at the preceding deadline even
//! if the CPU next polls much later. Stop draining when busy again past
//! the access time, when empty, or on Off, which discards remaining words.
//! Thus a queued Show cannot change the visible buffer prematurely.
//!
//! For T5, the GO estimate in 50 MHz clocks is
//! floor(1.10 × (1248 + sum of cell costs)). Per cell start at 90 + sprite count. Add the following charges,
//! rounding down the summed cost of each cell once.
//!
//! * Each enabled layer with invalid zero dimensions or tile side costs 6.
//!   A valid bitmap costs 120 plus a charge for 128 pixels. Pixel charge
//!   is 3 clocks for 8-bit and 1.5 for 4-bit graphics.
//! * Each valid tile layer starts at 56. In each scanline split the cell at
//!   tile boundaries. Charge 2 per segment. For a populated, unbroken tile
//!   add 8 and the pixel charge for the segment's length. Each distinct
//!   tile ordinal fetched costs 9 for SRAM or 18 for PSRAM plus 10 if break
//!   masking is enabled. Remember only the first 48 ordinals per layer and
//!   cell, charging later uncached accesses every time.
//! * Each intersecting sprite costs 12 plus 10 per intersecting scanline
//!   and 3 per covered pixel including transparent pixels. Each nonzero
//!   source pixel with blending adds 14.
//!
//! The model does not resolve exact pin arbitration. D86–92 reports 16
//! successful v4 console checks and 304 stress checks, but memory retries
//! and copy time varied with bus traffic. Exact timing under contention
//! and cold SRAM contents remain unknown.
//!
//! ## Derived synthetic checks
//!
//! From the preceding contracts, all selector words below are hexadecimal.
//! These are independently calculated examples, not console measurements.
//!
//! 1. Read 3F868C, 3FB090 and 3F1802. Expect two mapper reads then C100.
//!    Selector 2000 alone sets error (C108). Selector 4400 clears it.
//!    Selector 7C00 disables. A following read of 3E0000 uses the mapper.
//! 2. After keying, send 6400, 2001, 2001 and four 2000 words to configure
//!    one cell. Send 4401, 6C00, 6801 at the same timestamp. Expect C101
//!    during composition and C104 after 29420 ns (1471 clocks). Counter 4
//!    gives 22. Picture word 3E0000 is zero and map words at 3EFC00 and
//!    3EFC02 are 0001 and 0000. A new 4400, 6C00 with delayed 6800 shows
//!    an empty map without clearing unselected pixels.
//! 3. For that one-cell field, populate PSRAM byte 0 with A3. Configure
//!    layer zero with 4C44, 2000, 2000, 2002, 2001, 2001 and five 2000
//!    words. Full composition yields repeated 0B04 words (high nibble
//!    first, palette offset 1). Scroll with 5000, 2001, 2000 to obtain
//!    040B on the next full frame.
//! 4. With no layers, use PSRAM bytes 01, 02, 03 at byte address 0.
//!    Begin with 4400. Submit 4801, 3FFF, 2000, 2003, 2001, 2003, 2000,
//!    2000, 200A. Go and show the result after busy clears. The first
//!    word is 0C0B (horizontal mirror, origin −1 and palette offset 10).
//!    The latest sprite and cell counts are both one.
//!
//! # Known unknowns
//!
//! - [U-0967] — PSRAM arbitration, retries under contention and cold SRAM
//!   contents.
//!
//! # References
//!
//! Letters below name pinned files and numbers their source lines.
//!
//! * [A](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/ares/md/cartridge/board/everdrive-pro.cpp)
//!   is the ares CD32X integration.
//!   [H](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/ares/md/cartridge/board/cartfx/cartfx.h)
//!   and [C](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/ares/md/cartridge/board/cartfx/cartfx.c)
//!   are its protocol description and behavioral model.
//! * [R](https://github.com/MicroNut99/CD32X-BootCamp/blob/26a0c122cc410573fd1211a43f9e9e37508f5424/cartfx/rtl/cfx_core.sv)
//!   is the FPGA design.
//!   [D](https://github.com/MicroNut99/CD32X-BootCamp/blob/26a0c122cc410573fd1211a43f9e9e37508f5424/cartfx/README.md)
//!   describes deployment and console tests.
//!   [B](https://github.com/MicroNut99/CD32X-BootCamp/blob/26a0c122cc410573fd1211a43f9e9e37508f5424/cartfx/quartus/RBF_SHA256.txt)
//!   lists the bitstreams.
//!
//! [U-0967]: archived source

use alloc::{collections::VecDeque, vec, vec::Vec};
mod paint;

const MASK: usize = 0x3_ffff;
const KEY: [u16; 3] = [0x4346, 0x5848, 0x0c01];
const LENGTH: [usize; 16] = [0, 1, 9, 11, 3, 3, 5, 6, 3, 7, 1, 1, 0, 0, 0, 1];
type Packet = [usize; 11];

fn pair(data: &[usize]) -> usize {
    data[0] * 8192 + data[1]
}
fn byte(ram: &[u8], addr: usize) -> u8 {
    ram[addr & 0xff_ffff]
}
fn word(ram: &[u8], addr: usize) -> u16 {
    u16::from_be_bytes([byte(ram, addr & !1), byte(ram, addr | 1)])
}

#[derive(Default, Clone)]
struct Scene {
    columns: usize,
    rows: usize,
    blend: usize,
    breaks: usize,
    full: bool,
    marks: [usize; 24],
    layers: [Packet; 4],
    sprites: Vec<Packet>,
    shade: Vec<u8>,
}
#[derive(Clone)]
struct Engine {
    enabled: bool,
    key: usize,
    error: bool,
    shown: usize,
    counters: [u16; 16],
    queue: VecDeque<u16>,
    deadline: u64,
    packet: Packet,
    used: usize,
    scene: Scene,
}
impl Default for Engine {
    fn default() -> Self {
        let mut counters = [0; 16];
        counters[8..=10].copy_from_slice(&[0x0c01, 5, 4]);
        Self {
            enabled: false,
            key: 0,
            error: false,
            shown: 0,
            counters,
            queue: VecDeque::new(),
            deadline: 0,
            packet: [0; 11],
            used: 0,
            scene: Scene {
                columns: 20,
                rows: 22,
                shade: vec![0; 4096],
                ..Scene::default()
            },
        }
    }
}

#[derive(Clone)]
pub struct Board {
    sram: Vec<u16>,
    engine: Engine,
}
impl Default for Board {
    fn default() -> Self {
        Self {
            sram: (0..=MASK)
                .map(|i| {
                    u16::try_from(i & 65535)
                        .unwrap()
                        .wrapping_mul(40503)
                        .wrapping_add(23130)
                })
                .collect(),
            engine: Engine::default(),
        }
    }
}
impl Board {
    pub fn reset(&mut self) {
        self.engine = Engine::default();
    }

    fn status(&self) -> u16 {
        let e = &self.engine;
        0xc100
            | u16::from(e.deadline != 0 || !e.queue.is_empty())
            | (u16::from(e.queue.len() >= 768) << 1)
            | ((u16::try_from(e.shown).unwrap()) << 2)
            | (u16::from(e.error) << 3)
    }
    /// # Panics
    /// Never: the command queue holds at most 1024 words.
    #[must_use]
    pub fn peek(&self, offset: u32) -> Option<u16> {
        let e = &self.engine;
        if !e.enabled {
            return None;
        }
        let w = (offset as usize & 65535) / 2;
        match offset >> 16 {
            0x3e => Some(self.sram[e.shown * 0x8000 + w]),
            0x3f => Some(match w {
                13 => u16::try_from(e.queue.len()).unwrap(),
                1..=15 => e.counters[w],
                _ => self.status(),
            }),
            _ => None,
        }
    }

    pub fn advance(&mut self, ram: &[u8], at: u64, hz: u64) -> u64 {
        let now =
            u64::try_from((u128::from(at) * 1_000_000_000) / u128::from(hz)).unwrap_or(u64::MAX);
        while self.engine.deadline != 0 && self.engine.deadline <= now {
            let when = self.engine.deadline;
            self.engine.deadline = 0;
            while self.engine.deadline == 0 {
                let Some(next) = self.engine.queue.pop_front() else {
                    break;
                };
                self.accept(next, ram, when);
            }
        }
        now
    }

    /// # Panics
    /// Never: the word address is masked to 16 bits first.
    pub fn read(&mut self, offset: u32, ram: &[u8], at: u64, hz: u64) -> Option<u16> {
        if offset < 0x3e_0000 {
            return None;
        }
        let now = self.advance(ram, at, hz);
        if offset < 0x3f_0000 {
            return self.peek(offset);
        }
        let w = u16::try_from(offset & 65535).unwrap() >> 1;
        let e = &mut self.engine;
        if !e.enabled {
            e.key = if w == KEY[e.key] {
                e.key + 1
            } else {
                usize::from(w == KEY[0])
            };
            if e.key != 3 {
                return None;
            }
            e.key = 0;
            e.enabled = true;
            e.used = 0;
        } else if w < 0x2000 {
            return self.peek(offset);
        } else if e.queue.len() == 1024 {
            e.counters[7] = e.counters[7].wrapping_add(1);
        } else {
            e.counters[11] = e.counters[11].wrapping_add(1);
            if e.deadline != 0 {
                e.queue.push_back(w);
            } else {
                self.accept(w, ram, now);
            }
        }
        Some(if self.engine.enabled {
            self.status()
        } else {
            0xc100
        })
    }

    fn accept(&mut self, w: u16, ram: &[u8], now: u64) {
        let e = &mut self.engine;
        if w >= 0x4000 {
            e.used = 0;
        } else if e.used == 0 {
            e.error = true;
            e.counters[12] = e.counters[12].wrapping_add(1);
            return;
        }
        e.packet[e.used] = usize::from(w & 0x1fff);
        if e.used == 0 {
            e.packet[0] = usize::from(w);
        }
        e.used += 1;
        let op = (e.packet[0] >> 10) & 15;
        if e.used < LENGTH[op] {
            return;
        }
        e.used = 0;
        let mut p = e.packet;
        p[0] &= 1023;
        let f = p[0];
        let scene = &mut e.scene;
        match op {
            1 => {
                scene.sprites.clear();
                scene.marks.fill(0);
                scene.full = f & 1 != 0;
                e.error = false;
            }
            2 => {
                if scene.sprites.len() >= 256 {
                    e.error = true;
                } else {
                    scene.sprite(p);
                }
            }
            3 => scene.layers[f & 3] = p,
            4 => scene.layers[f & 3][9..11].copy_from_slice(&p[1..3]),
            5 => {
                if f < 24 {
                    scene.marks[f] |= p[1] | ((p[2] & 255) << 13);
                }
            }
            6 => {
                self.sram[pair(&p[1..]) & MASK] =
                    u16::from_be_bytes([p[3].to_le_bytes()[0], p[4].to_le_bytes()[0]]);
            }
            7 => {
                let src = pair(&p[1..]);
                let dst = pair(&p[3..]);
                for i in 0..p[5] {
                    self.sram[(dst + i) & MASK] = word(ram, src + 2 * i);
                }
                if p[5] > 0 {
                    e.deadline = now.saturating_add(p[5] as u64 * 125);
                }
            }
            8 => {
                for (i, c) in scene.shade.iter_mut().enumerate() {
                    *c = byte(ram, pair(&p[1..]) + i);
                }
            }
            9 => {
                scene.columns = p[1].clamp(1, 21);
                scene.rows = p[2].clamp(1, 24);
                scene.blend = pair(&p[3..]);
                scene.breaks = pair(&p[5..]);
            }
            10 => e.shown = f & 1,
            11 => {
                let (cells, clocks) = scene.paint(ram, &mut self.sram, e.shown ^ 1);
                e.counters[1] = e.counters[1].wrapping_add(1);
                e.counters[2] = cells;
                e.counters[3] = u16::try_from(scene.sprites.len()).unwrap();
                e.counters[4] = u16::try_from(clocks / 64).unwrap_or(u16::MAX);
                e.deadline = now.saturating_add(u64::from(clocks) * 20);
            }
            15 => {
                e.enabled = false;
                e.key = 0;
                e.queue.clear();
            }
            _ => e.error = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Single-source protocol vectors from the module header.
    fn send(b: &mut Board, ram: &[u8], words: &[u16], ns: u64) -> u16 {
        let mut last = None;
        for &w in words {
            last = b.read(0x3f_0000 + u32::from(w) * 2, ram, ns, 1_000_000_000);
        }
        last.unwrap()
    }
    fn one() -> Board {
        let mut b = Board::default();
        assert_eq!(send(&mut b, &[], &KEY, 0), 0xc100);
        send(
            &mut b,
            &[],
            &[0x6400, 0x2001, 0x2001, 0x2000, 0x2000, 0x2000, 0x2000],
            0,
        );
        b
    }
    #[test]
    fn show_waits_for_the_hidden_cell_and_off_releases_the_mapper() {
        let mut b = one();
        assert_eq!(send(&mut b, &[], &[0x2000], 0), 0xc108);
        assert_eq!(send(&mut b, &[], &[0x4401, 0x6c00, 0x6801], 0), 0xc101);
        assert_eq!(send(&mut b, &[], &[0], 29419), 0xc101);
        assert_eq!(send(&mut b, &[], &[0], 29420), 0xc104);
        assert_eq!(send(&mut b, &[], &[4], 29420), 22);
        assert_eq!(b.peek(0x3e_fc00), Some(1));
        assert_eq!(b.peek(0x3e_0000), Some(0));
        assert_eq!(send(&mut b, &[], &[0x7c00], 29420), 0xc100);
        assert_eq!(b.peek(0x3e_0000), None);
    }
    #[test]
    fn packed_scroll_and_mirrored_clipped_sprite() {
        let mut b = one();
        let ram = [0xa3];
        send(
            &mut b,
            &ram,
            &[
                0x4c44, 0x2000, 0x2000, 0x2002, 0x2001, 0x2001, 0x2000, 0x2000, 0x2000, 0x2000,
                0x2000, 0x4401, 0x6c00, 0x6801,
            ],
            0,
        );
        send(&mut b, &ram, &[0], 100_000);
        assert_eq!(b.peek(0x3e_0000), Some(0x0b04));
        send(
            &mut b,
            &ram,
            &[0x5000, 0x2001, 0x2000, 0x6c00, 0x6800],
            100_000,
        );
        send(&mut b, &ram, &[0], 200_000);
        assert_eq!(b.peek(0x3e_0000), Some(0x040b));
        let mut b = one();
        send(
            &mut b,
            &[1, 2, 3],
            &[
                0x4400, 0x4801, 0x3fff, 0x2000, 0x2003, 0x2001, 0x2003, 0x2000, 0x2000, 0x200a,
                0x6c00, 0x6801,
            ],
            0,
        );
        assert_eq!(send(&mut b, &[], &[3], 100_000), 1);
        assert_eq!(b.peek(0x3e_0000), Some(0x0c0b));
    }
    #[test]
    fn upload_fifo_and_reset_preserve_sram() {
        let mut b = one();
        send(
            &mut b,
            &[12, 34],
            &[0x5c00, 0x2000, 0x2000, 0x2000, 0x2000, 0x2001],
            0,
        );
        assert_eq!(send(&mut b, &[], &[0x4400; 1025], 124), 0xc103);
        assert_eq!(send(&mut b, &[], &[7], 125), 1);
        b.reset();
        assert_eq!(send(&mut b, &[], &KEY, 126), 0xc100);
        assert_eq!(b.peek(0x3e_0000), Some(0x0c22));
    }
}
