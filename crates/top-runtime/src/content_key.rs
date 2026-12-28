// SPDX-License-Identifier: MPL-2.0
//! Every form of the key that settings and file stems use (ADR-0066 §1.4, §2.4).
//!
//! These strings are on players' disks, so a form here never changes (K1). A new
//! one is `<slug>-<kind>-<64 hex>` (K2), and a list of media uses
//! [`ContentId::set_key`](top_content::ContentId::set_key) (K3).

use sha2::{Digest, Sha256};
use top_core::CdRegion;

use crate::mdcd::cd_region_key;

pub const A8_BUILT_IN_GAME: &str = "a8-empty";
pub const A8_BASIC: &str = "a8-basic";
/// A Channel F with an empty slot: its firmware's own games.
pub const CHANNELF_EMPTY: &str = "channelf-empty";
pub const NGCD_EMPTY: &str = "ngcd-player";
pub const PCFX_EMPTY: &str = "pcfx-empty";
pub const TDO_EMPTY: &str = "tdo-empty";

/// Menu start of a declared console with no medium (ADR-0066 K5).
#[must_use]
pub fn empty_console(family: top_content::Family) -> String {
    format!("{}-empty", family.key())
}

const DC_DISC: &str = "dc-disc-";
const JAG_DIRECT: &str = "jag-direct-";
const JAG_DISC: &str = "jag-disc-";
const LIBRETRO: &str = "libretro-";
const MEGA_LD: &str = "mega-ld-";
const NEOGEO: &str = "neogeo-";
const NGCD_DISC: &str = "ngcd-disc-";
const ODYSSEY_CARD: &str = "odyssey-card-";
const PCECD: &str = "pcecd-";
const PCELD: &str = "pceld-";
const PCFX_DISC: &str = "pcfx-disc-";
const PCFX_PROGRAM: &str = "pcfx-exe-";
const PIPPIN_DISC: &str = "pippin-disc-";
const PSX_DISC: &str = "psx-disc-";
const SATURN_DISC: &str = "saturn-disc-";
const TDO_DISC: &str = "tdo-disc-";
const X32CD: &str = "32x-cd-";

pub(crate) fn hex(prefix: &str, bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut key = String::with_capacity(prefix.len() + bytes.len() * 2);
    key.push_str(prefix);
    for byte in bytes {
        let _ = write!(key, "{byte:02x}");
    }
    key
}

fn set(domain: &[u8], fingerprints: impl IntoIterator<Item = [u8; 32]>) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(domain);
    for fingerprint in fingerprints {
        digest.update(fingerprint);
    }
    digest.finalize().into()
}

/// A cartridge or disk image: its SHA-256 alone (K4).
#[must_use]
pub fn image(bytes: &[u8]) -> String {
    hex("", &Sha256::digest(bytes))
}

/// Whether this key belongs to a cartridge-free Atari XEGS start (K5).
#[must_use]
pub fn is_a8_console(key: &str) -> bool {
    matches!(key, A8_BUILT_IN_GAME | A8_BASIC)
}

/// The choices of an ordered Mega CD set. They are kept apart from
/// [`mega_cd_machine`], which follows the console that they decide.
#[must_use]
pub fn mega_cd_set(discs: impl IntoIterator<Item = [u8; 32]>) -> String {
    let digest = set(b"tower-of-power/mega-cd-disc-set/v1\0", discs);
    hex("mega-cd-disc-", &digest)
}

/// A Mega CD title on one machine.
#[must_use]
pub fn mega_cd_machine(fingerprint: [u8; 16]) -> String {
    hex("mega-cd-", &fingerprint)
}

#[must_use]
pub fn mega_cd_empty(region: CdRegion) -> String {
    format!("mega-cd-{}", cd_region_key(region))
}

/// An ordered 32X CD set.
#[must_use]
pub fn x32cd_set(discs: impl IntoIterator<Item = [u8; 32]>) -> String {
    hex(X32CD, &set(b"tower-of-power/32x-cd-disc-set/v1\0", discs))
}

#[must_use]
pub fn is_x32cd(key: &str) -> bool {
    key.starts_with(X32CD)
}

#[must_use]
pub fn mega_ld(manifest: [u8; 32]) -> String {
    hex(MEGA_LD, &manifest)
}

#[must_use]
pub fn mega_ld_empty(region: CdRegion) -> String {
    format!("{MEGA_LD}player-{}", cd_region_key(region))
}

#[must_use]
pub fn is_mega_ld(key: &str) -> bool {
    key.starts_with(MEGA_LD)
}

#[must_use]
pub fn ngcd_disc(fingerprint: [u8; 32]) -> String {
    hex(NGCD_DISC, &fingerprint)
}

#[must_use]
pub fn is_ngcd(key: &str) -> bool {
    key == NGCD_EMPTY || key.starts_with(NGCD_DISC)
}

/// A Neo Geo set goes by its name, not by its bytes.
#[must_use]
pub fn neogeo_set(name: &str) -> String {
    format!("{NEOGEO}{name}")
}

#[must_use]
pub fn is_neogeo_set(key: &str) -> bool {
    key.starts_with(NEOGEO)
}

/// A cabinet that the player built.
#[must_use]
pub fn neogeo_cabinet(id: &[u8; 16]) -> String {
    hex("cabinet-", id)
}

/// A game card of the Magnavox Odyssey, by the digest of its links.
#[must_use]
pub fn odyssey_card(digest: [u8; 32]) -> String {
    hex(ODYSSEY_CARD, &digest)
}

#[must_use]
pub fn is_odyssey_card(key: &str) -> bool {
    key.starts_with(ODYSSEY_CARD)
}

#[must_use]
pub fn tdo_disc(fingerprint: [u8; 32]) -> String {
    hex(TDO_DISC, &fingerprint)
}

/// The digits of a 3DO disc's key.
#[must_use]
pub fn tdo_disc_digits(key: &str) -> Option<&str> {
    key.strip_prefix(TDO_DISC)
}

#[must_use]
pub fn is_tdo(key: &str) -> bool {
    key == TDO_EMPTY || key.starts_with(TDO_DISC)
}

#[must_use]
pub fn jag_disc(fingerprint: [u8; 32]) -> String {
    hex(JAG_DISC, &fingerprint)
}

/// The digits of a Jaguar CD disc's key.
#[must_use]
pub fn jag_disc_digits(key: &str) -> Option<&str> {
    key.strip_prefix(JAG_DISC)
}

/// A Jaguar started from the command line.
#[must_use]
pub fn jag_direct(board: &str, region: &str, medium: &str) -> String {
    format!("{JAG_DIRECT}{board}-{region}-{medium}")
}

#[must_use]
pub fn is_jag_direct(key: &str) -> bool {
    key.starts_with(JAG_DIRECT)
}

/// A Jaguar with its CD unit, from the library or the command line.
#[must_use]
pub fn is_jag_cd(key: &str) -> bool {
    key.starts_with(JAG_DISC)
        || key
            .strip_prefix(JAG_DIRECT)
            .is_some_and(|rest| rest.starts_with("cd-"))
}

/// A PC Engine CD disc, by its catalogue SHA-1.
#[must_use]
pub fn pcecd(sha1: [u8; 20]) -> String {
    hex(PCECD, &sha1)
}

/// The catalogue SHA-1 in the key of a PC Engine CD disc.
#[must_use]
pub fn pcecd_digits(key: &str) -> Option<&str> {
    key.strip_prefix(PCECD)
}

#[must_use]
pub fn pceld(manifest: [u8; 32]) -> String {
    hex(PCELD, &manifest)
}

#[must_use]
pub fn is_pceld(key: &str) -> bool {
    key.starts_with(PCELD)
}

#[must_use]
pub fn pcfx_disc(fingerprint: [u8; 32]) -> String {
    hex(PCFX_DISC, &fingerprint)
}

#[must_use]
pub fn pcfx_program(bytes: &[u8]) -> String {
    hex(PCFX_PROGRAM, &Sha256::digest(bytes))
}

#[must_use]
pub fn is_pcfx(key: &str) -> bool {
    key == PCFX_EMPTY || key.starts_with(PCFX_DISC) || key.starts_with(PCFX_PROGRAM)
}

#[must_use]
pub fn pippin_disc(fingerprint: [u8; 32]) -> String {
    hex(PIPPIN_DISC, &fingerprint)
}

#[must_use]
pub fn is_pippin(key: &str) -> bool {
    key.starts_with(PIPPIN_DISC)
}

#[must_use]
pub fn psx_disc(fingerprint: [u8; 32]) -> String {
    hex(PSX_DISC, &fingerprint)
}

#[must_use]
pub fn is_psx(key: &str) -> bool {
    key.starts_with(PSX_DISC)
}

#[must_use]
pub fn saturn_disc(fingerprint: [u8; 32]) -> String {
    hex(SATURN_DISC, &fingerprint)
}

#[must_use]
pub fn is_saturn_disc(key: &str) -> bool {
    key.strip_prefix(SATURN_DISC)
        .is_some_and(|digits| digits.len() == 64 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[must_use]
pub fn dc_disc(fingerprint: [u8; 32]) -> String {
    hex(DC_DISC, &fingerprint)
}

#[must_use]
pub fn is_dc(key: &str) -> bool {
    key.starts_with(DC_DISC)
}

/// The file stem of a title in another project's core.
#[must_use]
pub fn libretro_title(core: &str, key: &str) -> String {
    format!("{LIBRETRO}{core}-{key}")
}

/// A title that a core opens by itself, by the digest of its path.
#[must_use]
pub fn libretro_path(digest: [u8; 32]) -> String {
    hex("libretro-path-", &digest)
}

/// A core that starts without a title.
#[must_use]
pub fn libretro_empty(core: &str) -> String {
    format!("{LIBRETRO}nogame-{core}")
}

#[must_use]
pub fn is_libretro(key: &str) -> bool {
    key.starts_with(LIBRETRO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tdo_disc_digits_strips_only_the_disc_prefix() {
        let digits = "1a".repeat(32);
        let key = tdo_disc([0x1a; 32]);
        assert_eq!(tdo_disc_digits(&key), Some(digits.as_str()));
        assert_eq!(tdo_disc_digits(TDO_EMPTY), None);
        assert_eq!(tdo_disc_digits(&digits), None);
    }
}
