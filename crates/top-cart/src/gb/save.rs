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

/// Decoded mapper-specific clock registers and caller-supplied time information.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tier2RtcImport<const N: usize> {
    pub registers: [u8; N],
    pub anchor: Option<u64>,
    pub elapsed_seconds: u64,
    pub warning: Option<RtcWarning>,
}

/// Read the canonical `HuC3` suffix or the legacy 17-byte clock suffix.
#[must_use]
pub fn decode_huc3_rtc(footer: &[u8], host_epoch: Option<u64>) -> Tier2RtcImport<256> {
    let parsed = match footer.len() {
        136 => decode_packed_rtc(footer, host_epoch),
        17 => {
            let epoch = footer.first_chunk().copied().map(u64::from_le_bytes);
            let mut registers = [0; 256];
            for (offset, start, count) in
                [(8, 0x10, 3), (10, 0x13, 4), (12, 0x58, 3), (14, 0x5b, 4)]
            {
                let mut value = u16::from_le_bytes([footer[offset], footer[offset + 1]]);
                for register in &mut registers[start..start + count] {
                    *register = value.to_le_bytes()[0] & 15;
                    value >>= 4;
                }
            }
            registers[0x5f] = footer[16] & 1;
            epoch.and_then(|epoch| restore_clock(registers, epoch, host_epoch))
        }
        _ => None,
    };
    parsed.unwrap_or_else(|| {
        let mut registers = [0; 256];
        if !footer.is_empty() {
            registers[0x10..0x17].fill(15);
        }
        absent_clock(registers, footer, host_epoch)
    })
}

/// Pack low-address nibbles into the low half of each byte.
#[must_use]
pub fn encode_huc3_rtc(registers: &[u8; 256], epoch: u64) -> [u8; 136] {
    encode_packed_rtc(registers, epoch)
}

/// Read the canonical 40-byte TAMA5 RTC suffix or ares's 15-byte split `.rtc` payload.
#[must_use]
pub fn decode_tama5_rtc(
    footer: &[u8],
    host_epoch: Option<u64>,
    default: [u8; 64],
) -> Tier2RtcImport<64> {
    let mut import = decode_packed_rtc(footer, host_epoch)
        .or_else(|| decode_ares_tama5_rtc(footer, host_epoch, default))
        .unwrap_or_else(|| absent_clock(default, footer, host_epoch));
    if import.registers[13] & 8 == 0 {
        import.elapsed_seconds = 0;
    }
    import
}

fn decode_ares_tama5_rtc(
    footer: &[u8],
    host_epoch: Option<u64>,
    default: [u8; 64],
) -> Option<Tier2RtcImport<64>> {
    if footer.len() != 15 {
        return None;
    }
    let (yr_lo, yr_hi, _) = decode_bcd(footer[0])?;
    let (month_lo, month_hi, month) = decode_bcd(footer[1])?;
    let (day_lo, day_hi, day) = decode_bcd(footer[2])?;
    let (hr_lo, hr_hi, hour) = decode_bcd(footer[3])?;
    let (minute_lo, minute_hi, minute) = decode_bcd(footer[4])?;
    let (sec_lo, sec_hi, second) = decode_bcd(footer[5])?;
    let flags = footer[6];
    let hour_24 = (flags & 0x08) != 0;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > if hour_24 { 23 } else { 12 }
        || minute > 59
        || second > 59
    {
        return None;
    }
    let saved = u64::from_le_bytes(*footer.last_chunk()?);
    let mut pages = default;
    pages[0] = sec_lo;
    pages[1] = sec_hi & 7;
    pages[2] = minute_lo;
    pages[3] = minute_hi & 7;
    pages[4] = hr_lo;
    pages[5] = if hour_24 {
        hr_hi & 3
    } else {
        (hr_hi & 1) | ((flags & 1) << 1)
    };
    pages[7] = day_lo;
    pages[8] = day_hi & 3;
    pages[9] = month_lo;
    pages[10] = month_hi & 1;
    pages[11] = yr_lo;
    pages[12] = yr_hi;
    pages[13] |= 8;
    pages[14] = flags >> 4;
    pages[0x1a] = u8::from(hour_24);
    pages[0x1b] = (flags >> 1) & 3;
    restore_clock(pages, saved, host_epoch)
}

const fn decode_bcd(byte: u8) -> Option<(u8, u8, u8)> {
    let lo = byte & 0x0f;
    let hi = byte >> 4;
    if lo <= 9 && hi <= 9 {
        Some((lo, hi, hi * 10 + lo))
    } else {
        None
    }
}

/// Encode the four packed TC8521AM pages and the confirmed epoch.
#[must_use]
pub fn encode_tama5_rtc(registers: &[u8; 64], epoch: u64) -> [u8; 40] {
    encode_packed_rtc(registers, epoch)
}

fn absent_clock<const N: usize>(
    registers: [u8; N],
    footer: &[u8],
    host_epoch: Option<u64>,
) -> Tier2RtcImport<N> {
    Tier2RtcImport {
        registers,
        anchor: host_epoch,
        elapsed_seconds: 0,
        warning: (!footer.is_empty()).then_some(RtcWarning::MalformedRtcFooter),
    }
}

fn restore_clock<const N: usize>(
    registers: [u8; N],
    saved: u64,
    host_epoch: Option<u64>,
) -> Option<Tier2RtcImport<N>> {
    (saved >= EARLIEST_RTC_EPOCH).then_some(Tier2RtcImport {
        registers,
        anchor: host_epoch.or(Some(saved)),
        elapsed_seconds: host_epoch.map_or(0, |now| now.saturating_sub(saved)),
        warning: host_epoch
            .filter(|&now| now < saved)
            .map(|_| RtcWarning::ClockRegression),
    })
}

fn decode_packed_rtc<const N: usize>(
    footer: &[u8],
    host_epoch: Option<u64>,
) -> Option<Tier2RtcImport<N>> {
    if footer.len() != N / 2 + 8 {
        return None;
    }
    let mut registers = [0; N];
    for (&byte, pair) in footer.iter().zip(registers.chunks_exact_mut(2)) {
        pair.copy_from_slice(&[byte & 15, byte >> 4]);
    }
    let saved = u64::from_le_bytes(*footer.last_chunk()?);
    restore_clock(registers, saved, host_epoch)
}

fn encode_packed_rtc<const N: usize, const OUT: usize>(
    registers: &[u8; N],
    epoch: u64,
) -> [u8; OUT] {
    let mut footer = [0; OUT];
    for (byte, pair) in footer.iter_mut().zip(registers.chunks_exact(2)) {
        *byte = (pair[0] & 15) | ((pair[1] & 15) << 4);
    }
    footer[N / 2..].copy_from_slice(&epoch.to_le_bytes());
    footer
}

pub const MBC6_SRAM_BYTES: usize = 0x8000;
pub const MBC6_FLASH_BYTES: usize = 0x10_0000;
pub const MBC6_HIDDEN_BYTES: usize = 256;
const MBC6_ARRAY_BYTES: usize = MBC6_SRAM_BYTES + MBC6_FLASH_BYTES;
const MBC6_HEADER: [u8; 8] = *b"GB6S\x01\0\0\0";
pub const MBC6_SAVE_BYTES: usize = MBC6_HEADER.len() + MBC6_ARRAY_BYTES + MBC6_HIDDEN_BYTES + 1;

/// Borrowed SRAM and flash arrays from a durable MBC6 image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mbc6Import<'a> {
    pub sram: &'a [u8],
    pub flash: &'a [u8],
    pub hidden: Option<&'a [u8]>,
    pub sector_zero_protected: bool,
}

impl<'a> Mbc6Import<'a> {
    /// Normalize split SRAM and flash arrays with no hidden data or protection latch.
    #[must_use]
    pub fn from_split(sram: &'a [u8], flash: &'a [u8]) -> Option<Self> {
        (sram.len() == MBC6_SRAM_BYTES && flash.len() == MBC6_FLASH_BYTES).then_some(Self {
            sram,
            flash,
            hidden: None,
            sector_zero_protected: false,
        })
    }
}

/// Decode the native v1 container or the raw concatenated SRAM and flash arrays.
#[must_use]
pub fn decode_mbc6_save(bytes: &[u8]) -> Option<Mbc6Import<'_>> {
    if bytes.len() == MBC6_ARRAY_BYTES {
        let (sram, flash) = bytes.split_at(MBC6_SRAM_BYTES);
        return Mbc6Import::from_split(sram, flash);
    }
    if bytes.len() != MBC6_SAVE_BYTES {
        return None;
    }
    let payload = bytes.strip_prefix(&MBC6_HEADER)?;
    let (arrays, extra) = payload.split_at(MBC6_ARRAY_BYTES);
    let (sram, flash) = arrays.split_at(MBC6_SRAM_BYTES);
    let (&protect, hidden) = extra.split_last()?;
    (protect <= 1).then_some(Mbc6Import {
        sram,
        flash,
        hidden: Some(hidden),
        sector_zero_protected: protect == 1,
    })
}

/// Encode v1 from SRAM and contiguous flash/hidden arrays.
#[must_use]
pub fn encode_mbc6_save(
    sram: &[u8],
    flash_and_hidden: &[u8],
    protected: bool,
) -> Option<alloc::vec::Vec<u8>> {
    if sram.len() != MBC6_SRAM_BYTES
        || flash_and_hidden.len() != MBC6_FLASH_BYTES + MBC6_HIDDEN_BYTES
    {
        return None;
    }
    let mut out = alloc::vec::Vec::with_capacity(MBC6_SAVE_BYTES);
    out.extend_from_slice(&MBC6_HEADER);
    out.extend_from_slice(sram);
    out.extend_from_slice(flash_and_hidden);
    out.push(u8::from(protected));
    Some(out)
}
