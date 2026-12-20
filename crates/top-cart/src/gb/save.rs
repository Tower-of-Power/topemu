// SPDX-License-Identifier: MPL-2.0

const EARLIEST_RTC_EPOCH: u64 = 852_076_800;
const MASKS: [u8; 5] = [0x3f, 0x3f, 0x1f, 0xff, 0xc1];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RtcWarning {
    ClockRegression,
    MalformedRtcFooter,
}

/// Normalized MBC3/MBC30 footer data for the session's RTC start and advance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mbc3RtcImport {
    pub live: [u8; 5],
    pub latched: [u8; 5],
    pub anchor: Option<u64>,
    pub elapsed_seconds: u64,
    pub warning: Option<RtcWarning>,
}

/// Decode only the suffix after SRAM. The caller supplies any host epoch.
#[must_use]
pub fn decode_mbc3_rtc(footer: &[u8], host_epoch: Option<u64>) -> Mbc3RtcImport {
    if footer.is_empty() {
        return Mbc3RtcImport {
            live: [0, 0, 0, 0, 0xc0],
            latched: [0, 0, 0, 0, 0xc0],
            anchor: host_epoch,
            elapsed_seconds: 0,
            warning: None,
        };
    }
    let Some((mut live, mut latched, saved)) =
        parse_footer(footer).filter(|&(_, _, saved)| saved >= EARLIEST_RTC_EPOCH)
    else {
        return Mbc3RtcImport {
            live: [0, 0, 0, 0, 0x80],
            latched: [0, 0, 0, 0, 0x80],
            anchor: host_epoch,
            elapsed_seconds: 0,
            warning: Some(RtcWarning::MalformedRtcFooter),
        };
    };
    mask_registers(&mut live);
    mask_registers(&mut latched);
    let elapsed_seconds = if live[4] & 0x40 != 0 {
        0
    } else {
        host_epoch.map_or(0, |now| now.saturating_sub(saved))
    };
    Mbc3RtcImport {
        live,
        latched,
        anchor: host_epoch.or(Some(saved)),
        elapsed_seconds,
        warning: host_epoch
            .filter(|&now| now < saved)
            .map(|_| RtcWarning::ClockRegression),
    }
}

fn parse_footer(bytes: &[u8]) -> Option<([u8; 5], [u8; 5], u64)> {
    let (live, latched, timestamp) = match bytes.len() {
        44 | 48 => (
            [bytes[0], bytes[4], bytes[8], bytes[12], bytes[16]],
            [bytes[20], bytes[24], bytes[28], bytes[32], bytes[36]],
            &bytes[40..],
        ),
        9 | 13 => {
            let live = *bytes.first_chunk::<5>()?;
            (live, live, &bytes[5..])
        }
        _ => return None,
    };
    let mut epoch = [0; 8];
    epoch[..timestamp.len()].copy_from_slice(timestamp);
    Some((live, latched, u64::from_le_bytes(epoch)))
}

fn mask_registers(registers: &mut [u8; 5]) {
    for (register, mask) in registers.iter_mut().zip(MASKS) {
        *register &= mask;
    }
}

/// Encode the canonical 48-byte suffix using the host's confirmed epoch.
#[must_use]
pub fn encode_mbc3_rtc(mut live: [u8; 5], mut latched: [u8; 5], epoch: u64) -> [u8; 48] {
    mask_registers(&mut live);
    mask_registers(&mut latched);
    let mut footer = [0; 48];
    for (register, field) in live
        .into_iter()
        .chain(latched)
        .zip(footer[..40].chunks_exact_mut(4))
    {
        field[0] = register;
    }
    footer[40..].copy_from_slice(&epoch.to_le_bytes());
    footer
}
