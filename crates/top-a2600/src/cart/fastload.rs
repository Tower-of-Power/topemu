// SPDX-License-Identifier: MPL-2.0
//! Supercharger fast load: the state a finished BIOS load leaves, as pure
//! functions (cartridge specification note 20, issue #1098).
//!
//! The functions here need no console. They choose the load a request wants
//! from the cassette's decoded `.a26` image, check it, and build the bytes of
//! the RAM pages, of RIOT RAM and of the registers that the real loader hands
//! the game. `top-core` applies them at the instruction boundary its trigger
//! picks, and writes the TIA, the timer and the 6507 itself.
//!
//! Choices this module makes where note 20 leaves room, each recorded in the
//! unknown that owns it:
//!
//! - The first load's delay bits are [`FIRST_LOAD_DELAY`] (U-3102).
//! - The accumulator is [`HANDOFF_A`] (U-3103).
//! - The address history at the handoff is [`HANDOFF_ADDRESS`] (U-3101).
//! - RAM pages a load does not supply keep what they held, so the star field
//!   and the power-on test residue are not modelled (U-3100).
//! - A recording (`.wav`) has no decoded loads, so a fast load declines it.

use super::tape::{
    CHECKSUM, HEADER_AT, HEADER_LEN, MAP_AT, MAX_PAGES, PAGE_LEN, SUM_AT, Tape, sum,
};

/// The 6507's program counter at the handoff: the loader's stub in RIOT RAM.
pub const HANDOFF_PC: u16 = 0x00fa;
/// X, Y and S at the handoff. The loader resets the stack pointer.
pub const HANDOFF_X: u8 = 0xff;
pub const HANDOFF_Y: u8 = 0x00;
pub const HANDOFF_S: u8 = 0xff;
/// Delay bits (D7–D5 of RIOT RAM `$80`) a first load leaves. The real loader
/// calibrates them against the write pulse: the differential test of note 20
/// read `$60` on every synthesized tape (U-3102).

pub const FIRST_LOAD_DELAY: u8 = 0x60;
/// The accumulator at the handoff. It is the completion screen's frame counter
/// and follows the tape's trailing signal. Every tape a fast load can read is
/// synthesized with the same footer, and the differential test read `$62` after
/// every one of them, first loads and multi-loads alike (U-3103).
pub const HANDOFF_A: u8 = 0x62;
/// Pin address of the cycle before the first fetch of `$00FA`: the high
/// operand byte of the loader's final `JMP $00FA`, which note 20 puts at BIOS
/// `$FA1A` (U-3101).
pub const HANDOFF_ADDRESS: u16 = 0x1a1c;
/// The stub in RIOT RAM `$FA`–`$FD`: `CMP $FFF8`, then the opcode of `JMP`
/// absolute, whose operand is the execution address in `$FE` and `$FF`. The
/// compare reads the control hotspot, which applies the held byte.
pub const STUB: [u8; 4] = [0xcd, 0xf8, 0xff, 0x4c];
/// Offsets in the 128 bytes of RIOT RAM, where index 0 is `$80`.
pub const CONTROL_AT: usize = 0x00;
pub const WANTED_AT: usize = 0x7a;
const CLEARED_END: usize = 0x1d;
const STUB_AT: usize = 0x7a;
const ADDRESS_AT: usize = 0x7e;
/// Bytes in a RAM bank, and the bit of the control byte that D7–D5 occupy.
const BANK_LEN: usize = 2048;
const DELAY_MASK: u8 = 0xe0;

/// What took the loader to a handoff.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Trigger {
    /// The BIOS reset-vector target: the power-on test and a first load.
    First,
    /// The guest's jump to the loader (`$F800` or `$F80A`) for a later load.
    Loader,
}

/// Why a fast load stands aside and leaves the request to the real loader.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decline {
    /// The board has no cassette, or a recording that has no decoded loads.
    NoLoads,
    /// No load ahead of the head asks for the wanted ID.
    NoLoad,
    /// The first load ahead of the head has a higher ID than the wanted one.
    HigherId,
    /// The selected load's header is malformed or does not sum to `$55`.
    Header,
    /// A page's map byte, bank or checksum is wrong.
    Page(usize),
}

/// The eight header bytes of a load (note 13).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    pub execution: u16,
    pub control: u8,
    pub pages: usize,
    pub id: u8,
}

/// Read and check the header of a load block.
///
/// # Errors
/// [`Decline::Header`] for a short block, a sum other than `$55` and a page
/// count outside 1 to 24.
pub fn header(block: &[u8]) -> Result<Header, Decline> {
    let bytes = block
        .get(HEADER_AT..HEADER_AT + HEADER_LEN)
        .ok_or(Decline::Header)?;
    let pages = usize::from(bytes[3]);
    if sum(bytes) != CHECKSUM || pages == 0 || pages > MAX_PAGES {
        return Err(Decline::Header);
    }
    Ok(Header {
        execution: u16::from_le_bytes([bytes[0], bytes[1]]),
        control: bytes[2],
        pages,
        id: bytes[5],
    })
}

/// One page of a load: its destination and its 256 payload bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Page<'a> {
    /// Offset in the 6 KiB of cartridge RAM: bank, then page, as the map byte
    /// of note 13 gives them.
    pub offset: usize,
    pub payload: &'a [u8],
}

/// The page `index` of a load whose header has been read.
///
/// # Errors
/// [`Decline::Page`] when the map byte has bits 7–5 set or names bank 3, or
/// when the map byte, checksum byte and payload do not sum to `$55`.
pub fn page(block: &[u8], index: usize) -> Result<Page<'_>, Decline> {
    let bad = Decline::Page(index);
    let map = *block.get(MAP_AT + index).ok_or(bad)?;
    let checksum = *block.get(SUM_AT + index).ok_or(bad)?;
    let payload = block
        .get(index * PAGE_LEN..(index + 1) * PAGE_LEN)
        .ok_or(bad)?;
    let bank = usize::from(map & 3);
    let ok = map & 0xe0 == 0
        && bank != 3
        && sum(payload).wrapping_add(map).wrapping_add(checksum) == CHECKSUM;
    if !ok {
        return Err(bad);
    }
    Ok(Page {
        offset: bank * BANK_LEN + usize::from((map >> 2) & 7) * PAGE_LEN,
        payload,
    })
}

/// The load a request selected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Selection {
    /// Position of the load in file order.
    pub index: usize,
    pub header: Header,
}

/// Scan the loads ahead of the head forward in file order and select the first
/// whose ID is `wanted`, as the BIOS does with the signal. A load whose lead-in
/// the head has already passed is behind it. A lower ID is skipped, and a
/// higher one makes the real loader abandon the attempt, so the fast load
/// declines. The checksums of the selected load are checked before anything
/// is written, and a bad block declines instead of being repaired.
///
/// # Errors
/// See [`Decline`].
pub fn select(tape: &Tape, position: u64, wanted: u8) -> Result<Selection, Decline> {
    for index in 0..tape.loads().len() {
        let Some(leader) = tape.leader(index) else {
            break;
        };
        if position > leader {
            continue;
        }
        let block = tape.block(index).ok_or(Decline::NoLoads)?;
        let header = header(block)?;
        if header.id < wanted {
            continue;
        }
        if header.id > wanted {
            return Err(Decline::HigherId);
        }
        for page_index in 0..header.pages {
            page(block, page_index)?;
        }
        return Ok(Selection { index, header });
    }
    if tape.loads().is_empty() || tape.block(0).is_none() {
        return Err(Decline::NoLoads);
    }
    Err(Decline::NoLoad)
}

/// The control byte the loader applies: the header's, with the delay bits the
/// loader holds. A first load has calibrated them. A later load keeps D7–D5 of
/// `$80` as the guest left them on entry.
pub const fn final_control(trigger: Trigger, entry: u8, header: &Header) -> u8 {
    let delay = match trigger {
        Trigger::First => FIRST_LOAD_DELAY,
        Trigger::Loader => entry & DELAY_MASK,
    };
    header.control | delay
}

/// Rewrite the 128 bytes of RIOT RAM (index 0 is `$80`) as the loader leaves
/// them: the control byte in `$80`, `$81`–`$9D` zero, the stub in `$FA`–`$FD`
/// and the execution address in `$FE` and `$FF`. A first load zeroes the rest
/// too, because the power-on test and the loader clear all of it. A later load
/// leaves `$9E`–`$F9` to the guest.
pub fn riot_ram(ram: &mut [u8; 128], trigger: Trigger, control: u8, execution: u16) {
    match trigger {
        Trigger::First => ram.fill(0),
        Trigger::Loader => ram[CONTROL_AT + 1..=CLEARED_END].fill(0),
    }
    ram[CONTROL_AT] = control;
    ram[STUB_AT..STUB_AT + STUB.len()].copy_from_slice(&STUB);
    ram[ADDRESS_AT..].copy_from_slice(&execution.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::super::tape::{BLOCK_LEN, test_load, test_program};
    use super::*;
    use alloc::vec::Vec;

    fn tape(loads: &[(u8, u8)]) -> Tape {
        let image: Vec<u8> = loads
            .iter()
            .flat_map(|&(id, pages)| test_load(id, pages, 1))
            .collect();
        Tape::from_a26(&image).unwrap()
    }

    #[test]
    fn the_zero_page_of_a_first_load_is_zero_but_for_the_control_byte_and_the_stub() {
        let mut ram = [0x5a; 128];
        riot_ram(&mut ram, Trigger::First, 0x2b, 0xf123);
        let mut expected = [0; 128];
        expected[0] = 0x2b;
        expected[0x7a..0x7e].copy_from_slice(&[0xcd, 0xf8, 0xff, 0x4c]);
        expected[0x7e] = 0x23;
        expected[0x7f] = 0xf1;
        assert_eq!(ram, expected);
    }

    #[test]
    fn a_later_load_keeps_the_guest_bytes_between_9e_and_f9() {
        let mut ram = [0x5a; 128];
        riot_ram(&mut ram, Trigger::Loader, 0x2b, 0xf123);
        assert_eq!(ram[0], 0x2b);
        assert!(ram[1..=0x1d].iter().all(|&b| b == 0));
        assert!(ram[0x1e..0x7a].iter().all(|&b| b == 0x5a));
        assert_eq!(ram[0x7a..0x7e], STUB);
        assert_eq!(ram[0x7e..], [0x23, 0xf1]);
    }

    #[test]
    fn the_delay_bits_come_from_the_calibration_or_from_the_entry() {
        let header = Header {
            execution: 0xf000,
            control: 0x0b,
            pages: 1,
            id: 0,
        };
        assert_eq!(final_control(Trigger::First, 0xff, &header), 0x6b);
        assert_eq!(final_control(Trigger::Loader, 0xf7, &header), 0xeb);
        // A header that carries delay bits of its own keeps them.
        let own = Header {
            control: 0x40,
            ..header
        };
        assert_eq!(final_control(Trigger::Loader, 0x20, &own), 0x60);
    }

    #[test]
    fn a_load_is_selected_by_id_scanning_forward_from_the_head() {
        let tape = tape(&[(0, 1), (4, 1), (5, 1)]);
        let [a, b] = [0, 1].map(|i| tape.loads()[i].start);
        assert_eq!(select(&tape, a, 0).unwrap().index, 0);
        // A lower ID is skipped without a write.
        assert_eq!(select(&tape, a, 4).unwrap().index, 1);
        assert_eq!(select(&tape, a, 5).unwrap().index, 2);
        assert_eq!(select(&tape, b, 5).unwrap().index, 2);
        // A higher ID makes the loader give up.
        assert_eq!(select(&tape, a, 3), Err(Decline::HigherId));
        // The head past a load's lead-in leaves it behind.
        assert_eq!(select(&tape, b, 0), Err(Decline::HigherId));
        assert_eq!(
            select(&tape, tape.load_end(2).unwrap(), 5),
            Err(Decline::NoLoad)
        );
        // The silence before the leader still counts as ahead of the head.
        let silence = tape.leader(1).unwrap();
        assert_eq!(select(&tape, silence, 4).unwrap().index, 1);
        // Past it, load 2 is the next one ahead and asks for more than 4.
        assert_eq!(select(&tape, silence + 1, 4), Err(Decline::HigherId));
    }

    #[test]
    fn a_selected_load_names_its_execution_address_and_control() {
        let tape = Tape::from_a26(&test_program(0, 0xf456, 0x0d, 0x06, &[0xea; 16])).unwrap();
        let chosen = select(&tape, 0, 0).unwrap();
        assert_eq!(
            chosen.header,
            Header {
                execution: 0xf456,
                control: 0x0d,
                pages: 1,
                id: 0
            }
        );
        let block = tape.block(0).unwrap();
        assert_eq!(block.len(), BLOCK_LEN);
        let page = page(block, 0).unwrap();
        // Map byte 6: page 1 of bank 2.
        assert_eq!(page.offset, 2 * 2048 + 256);
        assert_eq!(&page.payload[..3], &[0xea; 3]);
    }

    #[test]
    fn a_bad_header_or_page_declines_and_is_never_repaired() {
        let mut block = test_load(0, 2, 1);
        assert!(header(&block).is_ok());
        // Header sum.
        block[HEADER_AT + 4] ^= 1;
        assert_eq!(header(&block), Err(Decline::Header));
        block[HEADER_AT + 4] ^= 1;
        // Page count outside 1 to 24.
        for pages in [0, 25] {
            let mut bad = block.clone();
            bad[HEADER_AT + 3] = pages;
            bad[HEADER_AT + 4] = bad[HEADER_AT + 4].wrapping_sub(pages.wrapping_sub(2));
            assert_eq!(header(&bad), Err(Decline::Header), "{pages} pages");
        }
        // Payload sum, map byte bits 7-5 and bank 3.
        let mut bad = block.clone();
        bad[300] ^= 1;
        assert!(page(&bad, 0).is_ok());
        assert_eq!(page(&bad, 1), Err(Decline::Page(1)));
        for map in [0x20, 0x03] {
            let mut bad = block.clone();
            let total = sum(&bad[..PAGE_LEN]).wrapping_add(map);
            bad[MAP_AT] = map;
            bad[SUM_AT] = CHECKSUM.wrapping_sub(total);
            assert_eq!(page(&bad, 0), Err(Decline::Page(0)), "map {map:#x}");
        }
        assert_eq!(page(&block, 24), Err(Decline::Page(24)));
    }

    #[test]
    fn a_recording_has_no_decoded_loads() {
        let mut data = Vec::new();
        data.extend_from_slice(b"RIFF");
        data.extend_from_slice(&(36 + 4u32).to_le_bytes());
        data.extend_from_slice(b"WAVEfmt ");
        data.extend_from_slice(&16u32.to_le_bytes());
        data.extend_from_slice(&[1, 0, 1, 0]);
        data.extend_from_slice(&8000u32.to_le_bytes());
        data.extend_from_slice(&8000u32.to_le_bytes());
        data.extend_from_slice(&[1, 0, 8, 0]);
        data.extend_from_slice(b"data");
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&[255, 255, 0, 0]);
        let tape = Tape::from_wav(&data).unwrap();
        assert_eq!(select(&tape, 0, 0), Err(Decline::NoLoads));
    }
}
