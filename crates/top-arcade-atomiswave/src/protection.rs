// SPDX-License-Identifier: MPL-2.0
//! Atomiswave M2 authorized cartridge protection-device boundary.
//!
//! # Overview
//!
//! Atomiswave cartridges pair immutable program/data ROM sockets with board
//! protection logic that performs address-dependent 16-bit data transformation
//! during G1 DMA transfers (`docs/research/atomiswave/README.md` §4,
//! `docs/research/atomiswave/plan.md` §5 M2).
//!
//! This module defines the **observable clean-room boundary** only:
//!
//! - [`ProtectionProfile`] captures immutable inventory metadata describing
//!   what board and protection scheme a cartridge expects.
//! - [`ProtectionMaterial`] carries caller-supplied, owner-authorized
//!   protection input bound by PCB type and SHA-256 digests.
//! - [`ProtectionDevice`] abstracts an authorized hardware transform unit over
//!   16-bit G1 DMA words without mutating ROM sockets.
//! - [`ProtectionError`] explicitly refuses missing, truncated, board-mismatched,
//!   digest-mismatched, or unverified protection dependencies.
//!
//! # Clean-room & policy invariants
//!
//! 1. **Zero embedded keys or tables.** This crate contains no encryption keys,
//!    bit-permutation tables, S-boxes, recovery procedures, or bypasses.
//! 2. **Inventory vs. execution separation.** Inventory validation
//!    ([`validate_inventory`]) inspects board and material metadata without
//!    granting execution readiness. Protected media remains
//!    [`ProtectionReadiness::InventoryOnly`] until an authorized
//!    [`ProtectionDevice`] passes [`verify_execution`] (`plan.md` §5 M2).
//! 3. **Never substitute results.** When protection material or an authorized
//!    transform device is absent, truncated, or mismatched, every validation
//!    and DMA transform call returns an explicit [`ProtectionError`] — never
//!    raw passthrough bytes, zeroes, or synthetic headers.
//! 4. **Never key by title.** Validation binds exclusively to [`CartridgeBoard`]
//!    and SHA-256 content digests, never game titles or set names.
//! 5. **PIO vs. protected DMA separation.** As documented in `README.md` §4,
//!    PIO reads at `0x005F_7080` and protected G1 DMA transfers are distinct
//!    transactions even when addressing the same program socket.
//!
//! # Known unknowns
//!
//! - `U-5904` — Exact order of firmware POST diagnostics and ROM rejection.
//! - `U-5911` — Bank and socket boundary behaviour across PCB populations.
//! - `U-5912` — Cartridge write capability and flash overlays.
//!
//! # References
//!
//! - \[1] `docs/research/atomiswave/README.md:196–226` (Boot and protection
//!   boundary; `single-source` \[3]\[4], `official` ROM failure contract \[5]).
//! - \[2] `docs/research/atomiswave/plan.md:274–290` (M2 acceptance criteria).
//! - \[3] MAME `7713cf7196a5f412c206117ce2c0d01320e5379f`,
//!   `src/mame/sega/awboard.cpp:26–32`, `dc_atomiswave.cpp:122–126,205–208,864–877`.
//! - \[4] Flycast `6c97987589022eb883dcdc02c02ed69f1c44d247`,
//!   `core/hw/naomi/awcartridge.cpp:415–461`.

use crate::cart::{CartridgeBoard, CartridgeImage};
use alloc::boxed::Box;
use top_state::Pod;

/// Protection requirement class of a cartridge PCB (`README.md` §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum ProtectionScheme {
    /// Unprotected media (e.g., project-authored diagnostic ROMs).
    Unprotected = 0,
    /// Cartridge board logic applies address-dependent 16-bit transformation
    /// to G1 DMA reads using authorized external protection material.
    BoardLogicTransform = 1,
}

/// Immutable inventory metadata describing a cartridge's protection contract.
///
/// Contains no keys, transform tables, or title strings; binds solely to
/// [`CartridgeBoard`] and optional SHA-256 digests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProtectionProfile {
    /// Expected cartridge PCB family.
    pub board: CartridgeBoard,
    /// Whether authorized protection material and a transform device are needed.
    pub scheme: ProtectionScheme,
    /// Optional SHA-256 digest of the mounted program socket image.
    pub expected_program_digest: Option<[u8; 32]>,
    /// Optional SHA-256 digest of the authorized external protection material.
    pub expected_material_digest: Option<[u8; 32]>,
    /// Minimum valid byte length of external protection material when
    /// `scheme == ProtectionScheme::BoardLogicTransform`.
    pub min_material_bytes: usize,
    /// Observable hardware property (`README.md` §4): PIO reads at `+0x80`
    /// follow a separate transaction path from protected G1 DMA reads.
    pub pio_bypasses_transform: bool,
}

impl ProtectionProfile {
    /// Profile for unprotected media (such as project-owned diagnostics) on
    /// `board`.
    #[must_use]
    pub const fn unprotected(board: CartridgeBoard) -> Self {
        Self {
            board,
            scheme: ProtectionScheme::Unprotected,
            expected_program_digest: None,
            expected_material_digest: None,
            min_material_bytes: 0,
            pio_bypasses_transform: true,
        }
    }

    /// Profile requiring authorized board-logic protection material of at least
    /// `min_material_bytes` bytes (clamped to at least 1 byte at validation).
    #[must_use]
    pub const fn protected(
        board: CartridgeBoard,
        min_material_bytes: usize,
        expected_program_digest: Option<[u8; 32]>,
        expected_material_digest: Option<[u8; 32]>,
    ) -> Self {
        Self {
            board,
            scheme: ProtectionScheme::BoardLogicTransform,
            expected_program_digest,
            expected_material_digest,
            min_material_bytes,
            pio_bypasses_transform: true,
        }
    }

    /// Effective minimum byte length required for external material.
    #[must_use]
    pub const fn required_material_bytes(&self) -> usize {
        match self.scheme {
            ProtectionScheme::Unprotected => 0,
            ProtectionScheme::BoardLogicTransform => {
                if self.min_material_bytes == 0 {
                    1
                } else {
                    self.min_material_bytes
                }
            }
        }
    }
}

/// Caller-supplied, owner-authorized external protection material bound to a
/// specific cartridge PCB and program digest.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtectionMaterial {
    board: CartridgeBoard,
    program_digest: [u8; 32],
    material_digest: [u8; 32],
    payload: Box<[u8]>,
}

impl ProtectionMaterial {
    /// Construct protection material from external bytes, computing its
    /// deterministic SHA-256 digest immediately.
    #[must_use]
    pub fn new(board: CartridgeBoard, program_digest: [u8; 32], payload: Box<[u8]>) -> Self {
        let material_digest = sha256(&payload);
        Self {
            board,
            program_digest,
            material_digest,
            payload,
        }
    }

    #[must_use]
    pub const fn board(&self) -> CartridgeBoard {
        self.board
    }

    #[must_use]
    pub const fn program_digest(&self) -> [u8; 32] {
        self.program_digest
    }

    #[must_use]
    pub const fn material_digest(&self) -> [u8; 32] {
        self.material_digest
    }

    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// Explicit, typed refusal errors at the M2 protection boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProtectionError {
    /// Cartridge is recognized in inventory only; execution is refused until
    /// an authorized protection device is verified and bound.
    InventoryOnly,
    /// Protected cartridge requires external [`ProtectionMaterial`], but none
    /// was provided.
    MissingMaterial,
    /// Unprotected cartridge was unexpectedly given protection material.
    UnexpectedMaterial,
    /// Supplied protection material is empty or shorter than required.
    TruncatedMaterial { expected_min: usize, actual: usize },
    /// Cartridge PCB family does not match profile, material, or device.
    BoardMismatch {
        expected: CartridgeBoard,
        actual: CartridgeBoard,
    },
    /// Mounted program image digest does not match expected or material digest.
    ProgramDigestMismatch,
    /// Supplied protection material SHA-256 digest does not match profile.
    MaterialDigestMismatch,
    /// No authorized [`ProtectionDevice`] is bound for a protected cartridge.
    UnverifiedDevice,
    /// Bound protection device refused a specific G1 DMA word transaction.
    TransformFailed,
}

/// Separation between inventory inspection and verified execution readiness.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProtectionReadiness {
    /// Inventory metadata is well-formed, or a required dependency is missing;
    /// execution MUST remain refused.
    InventoryOnly(ProtectionError),
    /// All board, digest, material, and device checks succeeded.
    Ready(VerifiedProtection),
}

impl ProtectionReadiness {
    #[must_use]
    pub const fn is_ready(&self) -> bool {
        matches!(self, Self::Ready(_))
    }

    #[must_use]
    pub const fn verified(&self) -> Option<VerifiedProtection> {
        match self {
            Self::Ready(v) => Some(*v),
            Self::InventoryOnly(_) => None,
        }
    }

    #[must_use]
    pub const fn refusal(&self) -> Option<ProtectionError> {
        match self {
            Self::InventoryOnly(err) => Some(*err),
            Self::Ready(_) => None,
        }
    }
}

/// Proof token returned only after [`verify_execution`] passes every M2 check.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VerifiedProtection {
    board: CartridgeBoard,
    scheme: ProtectionScheme,
    program_digest: Option<[u8; 32]>,
    material_digest: Option<[u8; 32]>,
    pio_bypasses_transform: bool,
}

impl VerifiedProtection {
    #[must_use]
    pub const fn board(&self) -> CartridgeBoard {
        self.board
    }

    #[must_use]
    pub const fn scheme(&self) -> ProtectionScheme {
        self.scheme
    }

    #[must_use]
    pub const fn program_digest(&self) -> Option<[u8; 32]> {
        self.program_digest
    }

    #[must_use]
    pub const fn material_digest(&self) -> Option<[u8; 32]> {
        self.material_digest
    }

    #[must_use]
    pub const fn pio_bypasses_transform(&self) -> bool {
        self.pio_bypasses_transform
    }
}

/// Authorized hardware protection-device interface for G1 DMA word transforms.
///
/// Implementations must never embed unlicensed keys, key on game titles, or
/// substitute raw bytes when an internal check fails.
pub trait ProtectionDevice {
    /// Cartridge PCB family this protection device belongs to.
    fn board(&self) -> CartridgeBoard;

    /// Protection scheme implemented by this device.
    ///
    /// [`PassthroughProtection`] reports [`ProtectionScheme::Unprotected`];
    /// authorized board-logic hardware devices report
    /// [`ProtectionScheme::BoardLogicTransform`].
    fn scheme(&self) -> ProtectionScheme;

    /// Transform one little-endian 16-bit word read from physical cartridge
    /// byte address `cart_addr` during a G1 DMA transfer.
    ///
    /// # Errors
    /// Returns [`ProtectionError::TransformFailed`] (or another explicit error)
    /// if the transaction cannot be transformed.
    fn transform_dma_word(&self, cart_addr: u64, raw_word: u16) -> Result<u16, ProtectionError>;
}

/// Identity G1 DMA device valid **only** for verified
/// [`ProtectionScheme::Unprotected`] cartridges.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PassthroughProtection {
    board: CartridgeBoard,
}

impl PassthroughProtection {
    /// Construct a passthrough device for an already-verified unprotected
    /// cartridge. Refuses protected cartridges explicitly.
    ///
    /// # Errors
    /// Returns [`ProtectionError::UnverifiedDevice`] if `verified.scheme()` is
    /// not [`ProtectionScheme::Unprotected`].
    pub const fn from_verified(verified: VerifiedProtection) -> Result<Self, ProtectionError> {
        match verified.scheme {
            ProtectionScheme::Unprotected => Ok(Self {
                board: verified.board,
            }),
            ProtectionScheme::BoardLogicTransform => Err(ProtectionError::UnverifiedDevice),
        }
    }
}

impl ProtectionDevice for PassthroughProtection {
    fn board(&self) -> CartridgeBoard {
        self.board
    }

    fn scheme(&self) -> ProtectionScheme {
        ProtectionScheme::Unprotected
    }

    fn transform_dma_word(&self, _cart_addr: u64, raw_word: u16) -> Result<u16, ProtectionError> {
        Ok(raw_word)
    }
}

/// Validate cartridge inventory metadata and optional external protection
/// material WITHOUT asserting that an execution device is ready.
///
/// `actual_program_digest` should be computed from the mounted program socket
/// bytes (for example via [`sha256`]) whenever a program digest is bound.
///
/// # Errors
/// Explicitly refuses board mismatches, missing/unexpected/truncated material,
/// or program/material digest mismatches.
pub fn validate_inventory(
    image: &CartridgeImage,
    profile: &ProtectionProfile,
    actual_program_digest: Option<[u8; 32]>,
    material: Option<&ProtectionMaterial>,
) -> Result<(), ProtectionError> {
    if image.board() != profile.board {
        return Err(ProtectionError::BoardMismatch {
            expected: profile.board,
            actual: image.board(),
        });
    }

    if let Some(expected_prog) = profile.expected_program_digest {
        match actual_program_digest {
            Some(actual) if actual == expected_prog => {}
            _ => return Err(ProtectionError::ProgramDigestMismatch),
        }
    }

    match profile.scheme {
        ProtectionScheme::Unprotected => {
            if material.is_some() {
                return Err(ProtectionError::UnexpectedMaterial);
            }
            Ok(())
        }
        ProtectionScheme::BoardLogicTransform => {
            let Some(mat) = material else {
                return Err(ProtectionError::MissingMaterial);
            };
            if mat.board != profile.board {
                return Err(ProtectionError::BoardMismatch {
                    expected: profile.board,
                    actual: mat.board,
                });
            }
            let min_len = profile.required_material_bytes();
            if mat.payload.len() < min_len {
                return Err(ProtectionError::TruncatedMaterial {
                    expected_min: min_len,
                    actual: mat.payload.len(),
                });
            }
            if let Some(expected_prog) = profile.expected_program_digest
                && mat.program_digest != expected_prog
            {
                return Err(ProtectionError::ProgramDigestMismatch);
            }
            if let Some(actual_prog) = actual_program_digest
                && mat.program_digest != actual_prog
            {
                return Err(ProtectionError::ProgramDigestMismatch);
            }
            if let Some(expected_mat) = profile.expected_material_digest
                && mat.material_digest != expected_mat
            {
                return Err(ProtectionError::MaterialDigestMismatch);
            }
            Ok(())
        }
    }
}

/// Evaluate whether a cartridge is ready to execute under M2 rules, separating
/// inventory-only refusal from verified execution readiness.
///
/// For [`ProtectionScheme::BoardLogicTransform`], both valid
/// [`ProtectionMaterial`] and a board-matching authorized [`ProtectionDevice`]
/// are mandatory. Missing either returns [`ProtectionReadiness::InventoryOnly`].
#[must_use]
pub fn evaluate_readiness<D: ProtectionDevice>(
    image: &CartridgeImage,
    profile: &ProtectionProfile,
    actual_program_digest: Option<[u8; 32]>,
    material: Option<&ProtectionMaterial>,
    device: Option<&D>,
) -> ProtectionReadiness {
    match verify_execution(image, profile, actual_program_digest, material, device) {
        Ok(verified) => ProtectionReadiness::Ready(verified),
        Err(err) => ProtectionReadiness::InventoryOnly(err),
    }
}

/// Verify full M2 execution readiness for a mounted cartridge.
///
/// # Errors
/// Returns an explicit [`ProtectionError`] on any inventory, material, digest,
/// board, or device readiness failure. Never falls back to raw passthrough for
/// protected profiles.
pub fn verify_execution<D: ProtectionDevice>(
    image: &CartridgeImage,
    profile: &ProtectionProfile,
    actual_program_digest: Option<[u8; 32]>,
    material: Option<&ProtectionMaterial>,
    device: Option<&D>,
) -> Result<VerifiedProtection, ProtectionError> {
    if matches!(profile.scheme, ProtectionScheme::BoardLogicTransform)
        && material.is_none()
        && device.is_none()
    {
        return Err(ProtectionError::InventoryOnly);
    }

    validate_inventory(image, profile, actual_program_digest, material)?;

    match profile.scheme {
        ProtectionScheme::Unprotected => {
            if let Some(dev) = device {
                if dev.board() != profile.board {
                    return Err(ProtectionError::BoardMismatch {
                        expected: profile.board,
                        actual: dev.board(),
                    });
                }
                if dev.scheme() != ProtectionScheme::Unprotected {
                    return Err(ProtectionError::UnverifiedDevice);
                }
            }
            Ok(VerifiedProtection {
                board: profile.board,
                scheme: ProtectionScheme::Unprotected,
                program_digest: actual_program_digest.or(profile.expected_program_digest),
                material_digest: None,
                pio_bypasses_transform: profile.pio_bypasses_transform,
            })
        }
        ProtectionScheme::BoardLogicTransform => {
            let Some(dev) = device else {
                return Err(ProtectionError::UnverifiedDevice);
            };
            if dev.board() != profile.board {
                return Err(ProtectionError::BoardMismatch {
                    expected: profile.board,
                    actual: dev.board(),
                });
            }
            if dev.scheme() != ProtectionScheme::BoardLogicTransform {
                return Err(ProtectionError::UnverifiedDevice);
            }
            let mat = material.ok_or(ProtectionError::MissingMaterial)?;
            Ok(VerifiedProtection {
                board: profile.board,
                scheme: ProtectionScheme::BoardLogicTransform,
                program_digest: actual_program_digest.or(profile.expected_program_digest),
                material_digest: Some(mat.material_digest),
                pio_bypasses_transform: profile.pio_bypasses_transform,
            })
        }
    }
}

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

fn sha256_compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut schedule = [0u32; 64];
    for (idx, chunk) in block.chunks_exact(4).enumerate() {
        schedule[idx] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    for idx in 16..64 {
        let s0 = schedule[idx - 15].rotate_right(7)
            ^ schedule[idx - 15].rotate_right(18)
            ^ (schedule[idx - 15] >> 3);
        let s1 = schedule[idx - 2].rotate_right(17)
            ^ schedule[idx - 2].rotate_right(19)
            ^ (schedule[idx - 2] >> 10);
        schedule[idx] = schedule[idx - 16]
            .wrapping_add(s0)
            .wrapping_add(schedule[idx - 7])
            .wrapping_add(s1);
    }

    let [
        mut v0,
        mut v1,
        mut v2,
        mut v3,
        mut v4,
        mut v5,
        mut v6,
        mut v7,
    ] = *state;
    for idx in 0..64 {
        let s1 = v4.rotate_right(6) ^ v4.rotate_right(11) ^ v4.rotate_right(25);
        let ch = (v4 & v5) ^ ((!v4) & v6);
        let temp1 = v7
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[idx])
            .wrapping_add(schedule[idx]);
        let s0 = v0.rotate_right(2) ^ v0.rotate_right(13) ^ v0.rotate_right(22);
        let maj = (v0 & v1) ^ (v0 & v2) ^ (v1 & v2);
        let temp2 = s0.wrapping_add(maj);

        v7 = v6;
        v6 = v5;
        v5 = v4;
        v4 = v3.wrapping_add(temp1);
        v3 = v2;
        v2 = v1;
        v1 = v0;
        v0 = temp1.wrapping_add(temp2);
    }

    state[0] = state[0].wrapping_add(v0);
    state[1] = state[1].wrapping_add(v1);
    state[2] = state[2].wrapping_add(v2);
    state[3] = state[3].wrapping_add(v3);
    state[4] = state[4].wrapping_add(v4);
    state[5] = state[5].wrapping_add(v5);
    state[6] = state[6].wrapping_add(v6);
    state[7] = state[7].wrapping_add(v7);
}

/// Deterministic FIPS 180-4 SHA-256 digest (`no_std`, zero dependencies) for
/// binding program sockets and external protection material without relying on
/// title strings.
#[must_use]
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hash: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let mut chunks = data.chunks_exact(64);
    for chunk in &mut chunks {
        let mut block = [0u8; 64];
        block.copy_from_slice(chunk);
        sha256_compress(&mut hash, &block);
    }

    let rem = chunks.remainder();
    let mut tail = [0u8; 64];
    tail[..rem.len()].copy_from_slice(rem);
    tail[rem.len()] = 0x80;
    if rem.len() >= 56 {
        sha256_compress(&mut hash, &tail);
        tail = [0u8; 64];
    }
    let bit_len = (data.len() as u64).wrapping_mul(8);
    tail[56..64].copy_from_slice(&bit_len.to_be_bytes());
    sha256_compress(&mut hash, &tail);

    let mut out = [0u8; 32];
    for (dst, word) in out.chunks_exact_mut(4).zip(hash) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    out
}
