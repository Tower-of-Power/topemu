// SPDX-License-Identifier: MPL-2.0
use super::{Bridge, CLOCK, CdBoard, CdConfig, CdMachine, CdScalars, MD, MdCd, MdMachine, System};
use crate::Composition;
use top_state::file::{
    self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy, Medium,
    Schema, SessionChunk, Visitor,
};
use top_state::{Scratch, StateError, Stateful};
use top_time::{DomainId, DomainTimebase, Time, Timebase};

impl FileMachine for CdMachine {
    fn validate_image(s: &CdScalars, config: &CdConfig, cut: Time) -> Result<(), StateError> {
        // Mega CD also admits live sub-CPU and drive cuts on the Sega grid.
        if matches!(
            cut.domain,
            DomainId::Ngcd
                | DomainId::Ngp
                | DomainId::NgMvs
                | DomainId::NgAes
                | DomainId::Gb
                | DomainId::Lynx
        ) {
            return Err(StateError::InvalidScalar);
        }
        let t = DomainTimebase::with_drive(config.epoch, config.drive);
        if !t.is_live(cut)
            || if let Some(pac) = &s.pac {
                pac.deadline()
            } else {
                s.board.cdd.deadline()
            }
            .into_iter()
            .chain(s.board.stream.next)
            .chain(s.board.stream.fade)
            .chain(s.board.cdc.valid_until)
            .min()
            .is_some_and(|edge| config.drive.compare(edge, t, cut).is_lt())
            || s.pac.as_ref().is_some_and(|pac| {
                pac.transport
                    .picture_at
                    .is_some_and(|edge| config.drive.compare(edge, t, cut).is_gt())
                    || pac.transport.raster_at.is_some_and(|edge| {
                        !t.is_live(Time::md(edge)) || t.cmp(Time::md(edge), cut).is_gt()
                    })
            })
            || t.cmp(super::cd(s.board.pcm.next), cut).is_lt()
            || t.align_up(&CLOCK, cut) != s.board.next_sub
            || s.board
                .gate
                .graphics
                .deadline(s.board.gate.word.main_blocked(), config.word)
                .is_some_and(|edge| edge < t.align_up(&super::graphics::OSCILLATOR, cut))
        {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(s, config)?;
        MdMachine::validate_image(&s.md, &config.md, Time::md(t.align_up(&MD, cut)))
    }
    fn visit_configured<V: Visitor>(&self, s: &mut CdScalars, v: &mut V) -> Result<(), Error> {
        Self::visit(s, v)?;
        if self.config.board == CdBoard::SegaPac {
            v.instance(
                Bridge::TAG,
                &Schema {
                    tag: Bridge::TAG,
                    version: Bridge::VERSION,
                    previous: None,
                },
                s.pac.as_mut().ok_or(StateError::InvalidScalar)?,
            )?;
        }
        Ok(())
    }

    fn visit<V: Visitor>(s: &mut CdScalars, v: &mut V) -> Result<(), Error> {
        MdMachine::visit_cd(&mut s.md, v)?;
        s.visit_expansion(v)
    }
}

impl CdScalars {
    pub(crate) fn visit_expansion<V: Visitor>(&mut self, v: &mut V) -> Result<(), Error> {
        self.cpu.visit_file(*b"CSUB", v)?;
        v.instance(
            *b"MCD ",
            &Schema {
                tag: CdMachine::CHUNK,
                version: CdMachine::VERSION,
                previous: None,
            },
            &mut self.board,
        )
    }
}
impl CdConfig {
    fn bram_identity(&self) -> IdentityField<'static> {
        IdentityField {
            name: "Mega CD backup RAM persistence key",
            bytes: self.bios.identity().region.bram_filename().as_bytes(),
        }
    }

    fn profile_identity(&self) -> &'static [u8] {
        if self.strict && self.board == CdBoard::MegaCd {
            b"strict"
        } else {
            self.profile().as_bytes()
        }
    }

    #[allow(clippy::too_many_lines)] // One field per bound hardware/profile contract.
    pub(crate) fn with_identity<T>(
        &self,
        f: impl FnOnce(&Identity<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.md.with_file_identity(|id| {
            let mut fields: alloc::vec::Vec<_> = id
                .fields
                .iter()
                .map(|field| IdentityField {
                    name: field.name,
                    bytes: field.bytes,
                })
                .collect();
            let mut manifest: alloc::vec::Vec<_> = id
                .manifest
                .iter()
                .map(|m| Medium {
                    hash: m.hash,
                    len: m.len,
                })
                .collect();
            manifest.push(Medium {
                hash: self.bios.identity().sha256,
                len: super::CD_BIOS_LEN as u64,
            });
            let bios_identity = self.bios.identity().identity_bytes();
            let phase = self.epoch.phase().to_be_bytes();
            let strict = [u8::from(self.strict)];
            let profile = self.word.bytes();
            let drive_phase = self.drive.0.phase().to_be_bytes();
            let media = self.disc_set_digest;
            let expansion_base = self.boot.base().to_be_bytes();
            if self.boot == super::Boot::Disc {
                fields.push(IdentityField {
                    name: "Mega CD expansion base",
                    bytes: &expansion_base,
                });
            }
            if self.board == CdBoard::SegaPac {
                fields.push(IdentityField {
                    name: "Mega CD board",
                    bytes: b"Sega PAC",
                });
            }
            let behaviour = super::BEHAVIOUR_EPOCH.to_be_bytes();
            fields.extend([
                IdentityField {
                    name: "Mega CD behaviour epoch",
                    bytes: &behaviour,
                },
                self.bram_identity(),
                IdentityField {
                    name: "Mega CD attachment",
                    bytes: match self.boot {
                        super::Boot::Cartridge => b"mode1",
                        super::Boot::Disc => b"mode2",
                    },
                },
                IdentityField {
                    name: "Mega CD BIOS identity",
                    bytes: &bios_identity,
                },
                IdentityField {
                    name: "Mega CD profile",
                    bytes: self.profile_identity(),
                },
                IdentityField {
                    name: "Mega CD PCM contract",
                    bytes: super::PCM_CONTRACT_VERSION.as_bytes(),
                },
                IdentityField {
                    name: "Mega CD ordered disc set",
                    bytes: &media,
                },
                IdentityField {
                    name: "Mega CD drive phase",
                    bytes: &drive_phase,
                },
                IdentityField {
                    name: "Mega CD Word RAM profile",
                    bytes: &profile,
                },
                IdentityField {
                    name: "Mega CD oscillator phase",
                    bytes: &phase,
                },
                IdentityField {
                    name: "Mega CD strict",
                    bytes: &strict,
                },
            ]);
            f(&Identity {
                fields: &fields,
                manifest: &manifest,
                ..*id
            })
        })
    }
}
pub struct CdFileTools {
    scratch: Scratch<CdMachine>,
    directory: Directory,
    bound: usize,
}
impl CdFileTools {
    #[must_use]
    pub const fn size_bound(&self) -> usize {
        self.bound
    }

    /// Inspect session metadata with this configuration's reusable directory.
    /// # Errors
    /// Returns the strict container reader's framing and checksum errors.
    pub fn session_chunks<'a>(
        &'a mut self,
        input: &'a [u8],
    ) -> Result<impl Iterator<Item = SessionChunk<'a>> + use<'a>, Error> {
        file::session_chunks(input, &mut self.directory)
    }
}
impl System<MdCd> {
    /// # Errors
    /// Refuses unrepresentable directory and buffer sizes.
    pub fn cd_file_tools(&self) -> Result<CdFileTools, Error> {
        self.cd_file_tools_with_session(0)
    }

    /// # Errors
    /// Refuses unrepresentable directory and buffer sizes.
    pub fn cd_file_tools_with_session(&self, session_chunks: usize) -> Result<CdFileTools, Error> {
        let mut scratch = Scratch::new(MdCd::scalar_seed(&self.machine.sys));
        let (bound, chunks) = self
            .machine
            .sys
            .config
            .with_identity(|id| file::buffer_requirements(&self.machine, id, &mut scratch))?;
        Ok(CdFileTools {
            scratch,
            directory: Directory::try_new(
                chunks.checked_add(session_chunks).ok_or(Error::Capacity)?,
            )?,
            bound,
        })
    }
    /// # Errors
    /// Refuses a short buffer, unregistered layout or provisional cut.
    pub fn save_cd_file(&self, out: &mut [u8], tools: &mut CdFileTools) -> Result<usize, Error> {
        self.save_cd_file_with_session(out, tools, &[])
    }

    /// # Errors
    /// Refuses a short buffer, unregistered layout or provisional cut.
    pub fn save_cd_file_with_session(
        &self,
        out: &mut [u8],
        tools: &mut CdFileTools,
        session: &[SessionChunk<'_>],
    ) -> Result<usize, Error> {
        self.machine.sys.config.with_identity(|id| {
            file::encode_with_session(&self.machine, id, out, &mut tools.scratch, session)
        })
    }

    /// # Errors
    /// Validates media, configuration and continuations before replacing the cut.
    pub fn load_cd_file_with_session<'a>(
        &mut self,
        input: &'a [u8],
        tools: &'a mut CdFileTools,
    ) -> Result<(LoadReport, impl Iterator<Item = SessionChunk<'a>> + use<'a>), Error> {
        let config = self.machine.sys.config.clone();
        let loaded = config.with_identity(|id| {
            file::decode_with_session(
                &mut self.machine,
                id,
                input,
                &mut tools.scratch,
                &mut tools.directory,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(loaded)
    }
    /// # Errors
    /// Validates media, configuration and continuations before replacing the cut.
    pub fn load_cd_file(
        &mut self,
        input: &[u8],
        tools: &mut CdFileTools,
    ) -> Result<LoadReport, Error> {
        self.load_cd_file_with_session(input, tools)
            .map(|(report, _)| report)
    }
}

#[cfg(test)]
#[test]
fn playable_profiles_bind_pcm_contract_in_file_identity() {
    use alloc::boxed::Box;
    use core::num::NonZeroU64;
    let board = crate::Board::EARLY_NTSC;
    let mode1 = System::power_on_cd(
        board,
        super::tests::loop_rom().into_boxed_slice(),
        0,
        false,
        NonZeroU64::MIN,
    )
    .unwrap();
    let mode2 = System::power_on_mode2(
        super::Mode2Config {
            board,
            options: crate::MdOptions::default(),
            bios: super::bios::test_bios(board),
            phase: 0,
            drive_phase: 0,
            strict: false,
            word: super::WordRamProfile::default(),
        },
        Box::default(),
        NonZeroU64::new(2).unwrap(),
    )
    .unwrap();
    for (system, profile) in [
        (&mode1, super::MSU_MD_NONSTRICT_PROFILE),
        (&mode2, super::CD_BOOT_NONSTRICT_PROFILE),
    ] {
        system
            .machine
            .sys
            .config
            .with_identity(|id| {
                assert_eq!(
                    id.fields
                        .iter()
                        .find(|f| f.name == "Mega CD PCM contract")
                        .unwrap()
                        .bytes,
                    super::PCM_CONTRACT_VERSION.as_bytes()
                );
                assert_eq!(
                    id.fields
                        .iter()
                        .find(|f| f.name == "Mega CD profile")
                        .unwrap()
                        .bytes,
                    profile.as_bytes()
                );
                Ok(())
            })
            .unwrap();
    }
}

/// Prior profile identities are refused before scalar decoding (pre-release decision).
#[cfg(test)]
#[test]
fn old_profiles_are_refused_with_identity_error_without_mutation() {
    use alloc::{boxed::Box, vec::Vec};
    use core::num::NonZeroU64;
    use top_state::file::{Identity, IdentityField};
    assert_eq!(
        super::MSU_MD_NONSTRICT_PROFILE,
        "msu-md-physical-nonstrict-v14"
    );
    assert_eq!(
        super::CD_BOOT_NONSTRICT_PROFILE,
        "mcd-cd-boot-nonstrict-v14"
    );
    let board = crate::Board::EARLY_NTSC;
    let mode1 = System::power_on_cd(
        board,
        super::tests::loop_rom().into_boxed_slice(),
        0,
        false,
        NonZeroU64::MIN,
    )
    .unwrap();
    let mode2 = System::power_on_mode2(
        super::Mode2Config {
            board,
            options: crate::MdOptions::default(),
            bios: super::bios::test_bios(board),
            phase: 0,
            drive_phase: 0,
            strict: false,
            word: super::WordRamProfile::default(),
        },
        Box::default(),
        NonZeroU64::new(2).unwrap(),
    )
    .unwrap();
    for (mut system, old_profile) in alloc::vec![
        (mode1, "msu-md-physical-nonstrict-v13"),
        (mode2, "mcd-cd-boot-nonstrict-v13"),
    ] {
        let mut tools = system.cd_file_tools().unwrap();
        let mut bytes = alloc::vec![0; tools.size_bound()];
        let used = system
            .machine
            .sys
            .config
            .with_identity(|id| {
                let fields: Vec<_> = id
                    .fields
                    .iter()
                    .map(|f| IdentityField {
                        name: f.name,
                        bytes: if f.name == "Mega CD profile" {
                            old_profile.as_bytes()
                        } else {
                            f.bytes
                        },
                    })
                    .collect();
                file::encode(
                    &system.machine,
                    &Identity {
                        fields: &fields,
                        ..*id
                    },
                    &mut bytes,
                    &mut tools.scratch,
                )
            })
            .unwrap();
        let before = super::tests::digest(&mut system);
        assert!(matches!(
            system.load_cd_file(&bytes[..used], &mut tools),
            Err(Error::Identity("Mega CD profile"))
        ));
        assert_eq!(before, super::tests::digest(&mut system));
    }
}
