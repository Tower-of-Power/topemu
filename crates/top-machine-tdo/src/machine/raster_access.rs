// SPDX-License-Identifier: MPL-2.0
//! Which ARM60 device accesses leave the raster alone (rule 7 of the Play
//! schedule).
//!
//! Before such an access the dots of the current line do not have to be
//! produced: it cannot read the beam position, change it, or change the dots
//! left on the line. The table lists every address this holds for. Any other
//! address ends the run of dots, so an unknown register is safe.
//!
//! What a line shows is latched before its first dot: the VDL entry with its
//! palettes and controls in CLIO, the geometry in MADAM and both source rows in
//! SAM. A line edge is a device deadline, so no access can run past it with the
//! dots of the old line still waiting.
//!
//! ## MADAM, offsets from `0x0330_0000`
//!
//! | Offsets | Registers | Why the raster does not notice |
//! |---|---|---|
//! | `0x0000`, `0x0004`, `0x000c` | revision, RAM layout, wait states | Used by later bus cycles and by the VDL fetch at a line edge, not by the line in progress |
//! | `0x0020..=0x0028` | abort, privilege fault, status | Fault latches of the CPU and DMA |
//! | `0x0044` | Anvil features | ROM decode |
//! | `0x0100..=0x01fc` | CEL control, geometry and PLUT | CEL writes RAM. The rows of the line are already in SAM |
//! | `0x0218..=0x027c` | RAM fences | Checked by CPU writes |
//! | `0x0300..=0x03fc` | MMU slots | Storage |
//! | `0x0400..=0x056c` | audio, XBUS and CEL DMA | Audio FIFOs and RAM |
//! | `0x0580..=0x05fc` | VDL pointer and the other DMA words | The next VDL fetch reads the pointer at a line edge |
//! | `0x0600..=0x069c`, `0x07f0..=0x07fc` | matrix unit | Works on its own stack |
//!
//! ## CLIO, offsets from `0x0340_0000`
//!
//! | Offsets | Registers | Why the raster does not notice |
//! |---|---|---|
//! | `0x0040..=0x006c` | interrupts, DMA mode, bad bits | A line interrupt is pending from its compare on, which is a device deadline |
//! | `0x0084`, `0x0088` | GPIO | ROM select, audio enable and watchdog. The video standard is an input strap |
//! | `0x0100..=0x0220` | timers | Clocked by the bus, not by the raster |
//! | `0x0300..=0x03cc` | FIFO reset and status, DMA requests | Audio and XBUS |
//! | `0x0400..=0x0414` | expansion bus control, DIPIR | XBUS |
//! | `0x17d0..=0x3ffc` | DSPP | Audio |
//!
//! ## Registers that end the run of dots
//!
//! - MADAM `0x0008` and `0x0570..=0x057c`: player bus, where a light gun reads
//!   the beam. MADAM `0x0040`: `HCNT`.
//! - CLIO `0x0000..=0x003c`: revision and system bits, line compares, video
//!   encoder, audio rate, soft reset, watchdog, `HCNT`, `VCNT`, and the seed
//!   that also restarts the dither noise. CLIO `0x0080`: `HDELAY`.
//! - CLIO `0x0500..=0x05fc`: XBUS, whose commands are reported with the beam
//!   position.
//! - SPORT, NVRAM and everything else.

/// Whether an ARM60 access to the device address `addr` can neither read nor
/// change the raster.
pub(super) const fn leaves_raster_alone(addr: u32) -> bool {
    match addr {
        0x0330_0000..=0x0330_07ff => matches!(
            addr & 0x7fc,
            0x0000
                | 0x0004
                | 0x000c
                | 0x0020..=0x0028
                | 0x0044
                | 0x0100..=0x01fc
                | 0x0218..=0x027c
                | 0x0300..=0x03fc
                | 0x0400..=0x056c
                | 0x0580..=0x05fc
                | 0x0600..=0x069c
                | 0x07f0..=0x07fc
        ),
        0x0340_0000..=0x0340_3fff => matches!(
            addr & 0x3ffc,
            0x0040..=0x006c
                | 0x0084
                | 0x0088
                | 0x0100..=0x0220
                | 0x0300..=0x03cc
                | 0x0400..=0x0414
                | 0x17d0..=0x3ffc
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};

    use top_clio::{Clio, ClioReadOutcome, ClioRevision, ClioStandard, ClioWriteOutcome};
    use top_madam::{Madam, MadamRevision};

    use super::leaves_raster_alone;

    const MADAM: u32 = 0x0330_0000;
    const CLIO: u32 = 0x0340_0000;

    /// The registers that end the run of dots, as the module header has them.
    const fn ends_the_dots(addr: u32) -> bool {
        matches!(
            addr,
            0x0330_0008
                | 0x0330_0040
                | 0x0330_0570..=0x0330_057c
                | 0x0340_0000..=0x0340_003c
                | 0x0340_0080
                | 0x0340_0500..=0x0340_05fc
        )
    }

    /// Offsets of MADAM that read as something or that a write changes.
    fn madam_registers(revision: MadamRevision) -> Vec<u32> {
        const VALUES: [u32; 2] = [0xffff_ffff, 0x5555_5554];
        // The control words of the matrix unit select its stack and start it.
        let filled = |value| {
            let mut madam = Madam::power_on(revision);
            for offset in (0..0x07f0).step_by(4) {
                madam.write_word(offset, value);
            }
            // A write clears it, so only a fault gives it a value.
            madam.record_abort(u32::MAX);
            madam
        };
        let reads = VALUES.map(filled);
        let writes = |offset, value| {
            let mut madam = Madam::power_on(revision);
            let before = *madam.state();
            madam.write_word(offset, value);
            *madam.state() != before
        };
        (0..0x800)
            .step_by(4)
            .filter(|&offset| {
                reads.iter().any(|madam| madam.peek_word(offset) != 0)
                    || VALUES.iter().any(|&value| writes(offset, value))
            })
            .collect()
    }

    fn clio_registers(revision: ClioRevision) -> Vec<u32> {
        let clio = || Clio::power_on(revision, ClioStandard::Ntsc);
        (0..0x4000)
            .step_by(4)
            .filter(|&offset| {
                clio().read_word(offset) != ClioReadOutcome::Unmapped
                    || clio().write_word(offset, 0) != ClioWriteOutcome::Unmapped
            })
            .collect()
    }

    #[test]
    fn every_register_is_on_one_list() {
        let mut registers = vec![];
        for revision in [
            MadamRevision::Green,
            MadamRevision::Preen,
            MadamRevision::Anvil,
        ] {
            let found = madam_registers(revision);
            assert!(found.len() > 300, "{} MADAM registers", found.len());
            registers.extend(found.iter().map(|offset| MADAM + offset));
        }
        for revision in [
            ClioRevision::Green,
            ClioRevision::Preen,
            ClioRevision::Anvil,
        ] {
            let found = clio_registers(revision);
            assert!(found.len() > 2000, "{} CLIO registers", found.len());
            registers.extend(found.iter().map(|offset| CLIO + offset));
        }
        for addr in registers {
            assert!(
                leaves_raster_alone(addr) != ends_the_dots(addr),
                "decide in the module header what {addr:#010x} does to the raster"
            );
        }
    }

    #[test]
    fn an_unlisted_address_ends_the_dots() {
        for addr in [0x0310_0000, 0x0320_0000, 0x0330_0048, 0x0340_0600] {
            assert!(!leaves_raster_alone(addr), "{addr:#010x}");
        }
        // The bytes of a register count as the register.
        assert!(leaves_raster_alone(MADAM + 0x07f3));
        assert!(!leaves_raster_alone(CLIO + 0x0033));
    }
}
