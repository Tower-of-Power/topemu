// SPDX-License-Identifier: MPL-2.0
//! Media of existing Mega Drive assemblies (ADR-0066 §2.6).
//!
//! Read the powered machine. The cartridge chain precedes the CD expansion.
//! A disc row uses the importer's canonical fingerprint and the length of
//! the normalized timeline in bytes (2352 main and 96 subchannel per frame,
//! as in the PC Engine CD manifest). All members have the same role because
//! they share one tray. Its selection is state, independent of this list.
//!
//! The settings keys, slot directories and movie roles predate this list.
//! In particular the movie continues to call the second slot `fitted_cartridge`.

use top_content::{ContentId, MediumId, MediumScheme, Profile};
use top_core::{CdBoard, CdMounts, MdMedium, MdMediumRole};

fn cartridge(role: &str, mounted: MdMedium) -> MediumId {
    MediumId {
        role: role.into(),
        scheme: MediumScheme::Sha256,
        digest: mounted.sha256,
        size: mounted.len,
    }
}

pub(crate) fn pass_through(session: &top_session::DebugSession) -> Option<ContentId> {
    let mounted = session.mounted_media();
    let [base, fitted, ..] = mounted.as_slice() else {
        return None;
    };
    if base.role != MdMediumRole::Cartridge || fitted.role != MdMediumRole::FittedCartridge {
        return None;
    }
    Some(ContentId {
        profile: Profile::from_key("sega.md")?,
        media: vec![
            cartridge("cartridge", *base),
            cartridge("cartridge.2", *fitted),
        ],
    })
}

pub(crate) fn cd(profile: &str, mounts: CdMounts<'_>) -> Option<ContentId> {
    if mounts.board != CdBoard::MegaCd {
        // The Sega PAC binds a LaserDisc package, including its video.
        return None;
    }
    let mut media =
        Vec::with_capacity(mounts.discs.len() + usize::from(mounts.cartridge.is_some()));
    if let Some(program) = mounts.cartridge {
        media.push(cartridge("cartridge", program));
    }
    for disc in mounts.discs {
        media.push(MediumId {
            role: "disc".into(),
            scheme: MediumScheme::Fingerprint,
            digest: disc.fingerprint()?,
            size: u64::from(disc.lead_out()) * (2352 + 96),
        });
    }
    Some(ContentId {
        profile: Profile::from_key(profile)?,
        media,
    })
}
