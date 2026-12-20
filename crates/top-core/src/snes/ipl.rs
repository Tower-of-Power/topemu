// SPDX-License-Identifier: MPL-2.0
//! S-SMP IPL overlay and boot identity. See ADR-0028 §7 and the public
//! protocol in `top-spc700/src/lib.rs` §5. The open image is project-authored.

use sha1::Sha1;
use sha2::{Digest, Sha256};

/// Image assembled from the project-authored `firmware/snes-ipl/ipl.s`.
pub(super) const OPEN_IPL: [u8; 64] = [
    0xcd, 0xef, 0xbd, 0xcd, 0x00, 0x7d, 0x8d, 0x78, 0xaf, 0xaf, 0xfe, 0xfc, 0x8f, 0xaa, 0xf4, 0x8f,
    0xbb, 0xf5, 0x78, 0xcc, 0xf4, 0xd0, 0xfb, 0xba, 0xf6, 0xda, 0x00, 0x8d, 0x00, 0xfa, 0xf4, 0xf4,
    0xf8, 0xf5, 0xf0, 0x17, 0x7e, 0xf4, 0xd0, 0xfc, 0xe4, 0xf5, 0xd7, 0x00, 0xcb, 0xf4, 0xfc, 0xd0,
    0x02, 0xab, 0x01, 0x7e, 0xf4, 0xf0, 0xf1, 0x10, 0xfa, 0x2f, 0xdc, 0x1f, 0x00, 0x00, 0xc0, 0xff,
];
const OPEN_SHA256: [u8; 32] = [
    0x9d, 0xee, 0x43, 0xaf, 0xcd, 0x98, 0x10, 0xfb, 0xa1, 0xf5, 0x6a, 0x5b, 0x64, 0xac, 0x66, 0xd3,
    0x20, 0xb8, 0x7a, 0x03, 0x59, 0x85, 0x55, 0xd4, 0x03, 0xfb, 0xac, 0x79, 0xb5, 0x15, 0x6b, 0x4a,
];
const STOCK_SHA256: [u8; 32] = [
    0xc9, 0x5f, 0x88, 0xb2, 0x99, 0x03, 0x0d, 0x5a, 0xfa, 0x55, 0xb1, 0x03, 0x1e, 0x2b, 0x5e, 0xf2,
    0xdf, 0xf6, 0x50, 0xc4, 0xb4, 0xe6, 0xbb, 0x6f, 0x8b, 0x13, 0x59, 0x43, 0x65, 0x21, 0x27, 0x8f,
];
const STOCK_SHA1: [u8; 20] = [
    0x97, 0xe3, 0x52, 0x55, 0x3e, 0x94, 0x24, 0x2a, 0xe8, 0x23, 0x54, 0x7c, 0xd8, 0x53, 0xee, 0xcd,
    0xa5, 0x5c, 0x20, 0xf0,
];

/// SNES audio boot firmware selection. Stock data comes from the caller.
#[derive(Clone, Copy, Debug, Default)]
pub enum IplRequest<'a> {
    #[default]
    OpenIpl,
    StockIpl(Option<&'a [u8]>),
}

/// Requested boot eligibility. Stock resolution verifies firmware identity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BootMode {
    #[default]
    Play,
    Hardcore,
    Ranked,
    Verify,
}

/// Resolved IPL kind and SHA-256, as used in savestate identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IplIdentity {
    OpenIpl([u8; 32]),
    StockIpl([u8; 32]),
}

impl IplIdentity {
    pub(super) const fn wire(self) -> (u8, [u8; 32]) {
        match self {
            Self::OpenIpl(hash) => (0, hash),
            Self::StockIpl(hash) => (1, hash),
        }
    }
}

/// Resolution failure before construction of the SNES machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IplError {
    MissingStockIpl,
    InvalidStockIpl,
    OpenIplIneligible(BootMode),
}

pub(super) fn resolve(
    request: IplRequest<'_>,
    mode: BootMode,
) -> Result<(IplIdentity, [u8; 64]), IplError> {
    match request {
        IplRequest::OpenIpl if mode == BootMode::Play => {
            Ok((IplIdentity::OpenIpl(OPEN_SHA256), OPEN_IPL))
        }
        IplRequest::OpenIpl => Err(IplError::OpenIplIneligible(mode)),
        IplRequest::StockIpl(None) => Err(IplError::MissingStockIpl),
        IplRequest::StockIpl(Some(image)) => {
            let image = <[u8; 64]>::try_from(image).map_err(|_| IplError::InvalidStockIpl)?;
            let sha256: [u8; 32] = Sha256::digest(image).into();
            let sha1: [u8; 20] = Sha1::digest(image).into();
            if sha256 == STOCK_SHA256 && sha1 == STOCK_SHA1 {
                Ok((IplIdentity::StockIpl(sha256), image))
            } else {
                Err(IplError::InvalidStockIpl)
            }
        }
    }
}
