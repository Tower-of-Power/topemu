// SPDX-License-Identifier: MPL-2.0
use super::{BEHAVIOUR_EPOCH, Machine, MdLink, Profile, S32xCd, Scalars, continuation_identity};
use crate::{MdMachine, System};
use top_state::file::{
    self, Directory, Error, FileMachine, LoadReport, MediaPolicy, Schema, SessionChunk, Visitor,
};
use top_state::{Scratch, Stateful, pod_struct};

// The island chunks own every in-flight transaction. This chunk ties those
// continuations to the shared MD slots and to the public cut in IDEN.
#[derive(Clone, Copy)]
struct LinkState {
    profile: Profile,
    projected: u64,
    md_links: [MdLink; 3],
    pcb_pages: Option<[u8; 2]>,
    cart_read: Option<crate::x32::CartRead>,
}
pod_struct!(LinkState {
    1 => profile: Profile, 2 => projected: u64, 3 => md_links: [MdLink; 3], 4 => pcb_pages: Option<[u8; 2]>,
    5 => cart_read: Option<crate::x32::CartRead>,
});

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, v: &mut V) -> Result<(), Error> {
        MdMachine::visit_cd(&mut s.host_cd.md, v)?;
        s.x.visit_cd(&mut s.link, v)?;
        s.host_cd.visit_expansion(v)?;
        let mut link = LinkState {
            profile: s.profile,
            projected: s.projected,
            md_links: s.md_links,
            pcb_pages: s.pcb_pages,
            cart_read: s.x.cart_read,
        };
        v.instance(
            *b"XCDL",
            &Schema {
                tag: Self::CHUNK,
                version: Self::VERSION,
                previous: None,
            },
            &mut link,
        )?;
        s.profile = link.profile;
        s.projected = link.projected;
        s.md_links = link.md_links;
        s.pcb_pages = link.pcb_pages;
        s.x.cart_read = link.cart_read;
        if let Some(pro) = &mut s.pro {
            v.instance(
                crate::x32::pro::PATH,
                &Schema {
                    tag: crate::x32::pro::PATH,
                    version: crate::x32::pro::VERSION,
                    previous: None,
                },
                pro,
            )?;
        }
        Ok(())
    }
}

/// Reusable File workspace for a compatible 32X CD machine.
pub struct S32xCdFileTools {
    scratch: Scratch<Machine>,
    directory: Directory,
    bound: usize,
}

impl S32xCdFileTools {
    /// Maximum byte length of a core File for this configuration.
    #[must_use]
    pub const fn size_bound(&self) -> usize {
        self.bound
    }

    /// Validate the File container and read its host chunks without loading it.
    ///
    /// # Errors
    /// Refuses a malformed File or one that exceeds the directory capacity.
    pub fn session_chunks<'a>(
        &'a mut self,
        input: &'a [u8],
    ) -> Result<impl Iterator<Item = SessionChunk<'a>>, Error> {
        file::session_chunks(input, &mut self.directory)
    }
}

impl System<S32xCd> {
    /// Allocate scalar scratch and a chunk directory for this configuration.
    ///
    /// # Errors
    /// Refuses unrepresentable sizes.
    pub fn x32cd_file_tools(&self, session_chunks: usize) -> Result<S32xCdFileTools, Error> {
        self.check_state_support()?;
        let mut scratch = self.state_scratch();
        let (bound, chunks) = self
            .machine()
            .config
            .with_identity(continuation_identity(), |id| {
                file::buffer_requirements(self.state(), id, &mut scratch)
            })?;
        Ok(S32xCdFileTools {
            scratch,
            directory: Directory::try_new(
                chunks.checked_add(session_chunks).ok_or(Error::Capacity)?,
            )?,
            bound,
        })
    }

    /// Encode the canonical cut. Persist the returned prefix of `out`.
    ///
    /// # Errors
    /// Refuses short buffers, provisional cuts and unregistered layouts.
    pub fn save_x32cd_file(
        &self,
        out: &mut [u8],
        tools: &mut S32xCdFileTools,
    ) -> Result<usize, Error> {
        self.save_x32cd_file_with_session(out, tools, &[])
    }

    /// Encode with session chunks. Add their encoded lengths to the buffer bound.
    ///
    /// # Errors
    /// Also refuses invalid or duplicate session keys.
    pub fn save_x32cd_file_with_session(
        &self,
        out: &mut [u8],
        tools: &mut S32xCdFileTools,
        session: &[SessionChunk<'_>],
    ) -> Result<usize, Error> {
        self.check_state_support()?;
        self.machine()
            .config
            .with_identity(continuation_identity(), |id| {
                file::encode_with_session(self.state(), id, out, &mut tools.scratch, session)
            })
    }

    /// Validate and restore a canonical 32X CD cut.
    ///
    /// # Errors
    /// Refuses incompatible identities, epochs, media, continuations and damaged data.
    pub fn load_x32cd_file(
        &mut self,
        input: &[u8],
        tools: &mut S32xCdFileTools,
    ) -> Result<LoadReport, Error> {
        self.load_x32cd_file_with_session(input, tools)
            .map(|(report, _)| report)
    }

    /// Restore the core state and lend validated session chunks to the caller.
    ///
    /// # Errors
    /// As for [`Self::load_x32cd_file`]. Reserve session directory entries with
    /// [`Self::x32cd_file_tools`].
    pub fn load_x32cd_file_with_session<'a>(
        &mut self,
        input: &'a [u8],
        tools: &'a mut S32xCdFileTools,
    ) -> Result<(LoadReport, impl Iterator<Item = SessionChunk<'a>> + use<'a>), Error> {
        self.check_state_support()?;
        let epoch = file::image_epoch(input)?;
        if epoch > BEHAVIOUR_EPOCH {
            return Err(Error::Newer);
        }
        if epoch != BEHAVIOUR_EPOCH {
            return Err(Error::Identity("32X CD behaviour epoch"));
        }
        let config = self.machine().config.clone();
        self.access(&crate::md::OWNER_KEY).replace_state(|machine| {
            config.with_identity(continuation_identity(), |id| {
                file::decode_with_session(
                    machine,
                    id,
                    input,
                    &mut tools.scratch,
                    &mut tools.directory,
                    MediaPolicy::Require,
                )
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::x32cd::{
        Boot, Power,
        tests::{build, power},
    };
    use crate::{
        CdBios, CdBiosStatus, CdLoadError, CdModel, CdRegion, CdSector, CdToc, CdTrack, EditError,
        Inspect, MdLoadError, Rewind, RunOutcome, S32xCdMode1Config, Silent, StateError, TableKind,
        Time,
    };
    use alloc::{boxed::Box, vec, vec::Vec};
    use core::{convert::Infallible, num::NonZeroU64, ops::Range};
    use top_bus::{Apply, AudioStem, Event, Flow, Observer, ProbeEvent};
    use top_cart::{CartError, Image};
    use top_state::{file::Key, xxh64};
    use top_time::DriveClock;

    const FILE_HEADER: usize = 22;
    const CHUNK_HEADER: usize = 23;
    const CHECKSUM: usize = 8;

    fn save(system: &System<S32xCd>, tools: &mut S32xCdFileTools) -> Vec<u8> {
        let mut bytes = vec![0; tools.size_bound()];
        let len = system.save_x32cd_file(&mut bytes, tools).unwrap();
        bytes.truncate(len);
        bytes
    }

    fn chunk(bytes: &[u8], key: Key) -> Option<Range<usize>> {
        let mut at = FILE_HEADER;
        while at < bytes.len() {
            let payload = at + CHUNK_HEADER;
            let len = u32::from_be_bytes(bytes[payload - 4..payload].try_into().unwrap()) as usize;
            let end = payload + len + CHECKSUM;
            if bytes[at..at + 4] == key.tag
                && bytes[at + 4..at + 8] == key.path
                && bytes[at + 8] == key.kind
            {
                return Some(at..end);
            }
            at = end;
        }
        None
    }

    fn rewrite_checksum(chunk: &mut [u8]) {
        let (body, checksum) = chunk.split_at_mut(chunk.len() - CHECKSUM);
        checksum.copy_from_slice(&xxh64(0, body).to_be_bytes());
    }

    fn adjust_end_count(bytes: &mut [u8], delta: i32) {
        let at = bytes.len() - (CHUNK_HEADER + 4 + CHECKSUM);
        let chunk = &mut bytes[at..];
        assert_eq!(&chunk[..4], b"END ");
        let payload = &mut chunk[CHUNK_HEADER..CHUNK_HEADER + 4];
        let count = u32::from_be_bytes(payload.try_into().unwrap());
        payload.copy_from_slice(&count.checked_add_signed(delta).unwrap().to_be_bytes());
        rewrite_checksum(chunk);
    }

    fn assert_refused(
        system: &mut System<S32xCd>,
        tools: &mut S32xCdFileTools,
        bytes: &[u8],
        expected: Error,
    ) {
        let before = save(system, tools);
        let cut = system.cut();
        let debug_epoch = system.debug_epoch;
        assert_eq!(system.load_x32cd_file(bytes, tools), Err(expected));
        assert_eq!(system.debug_epoch, debug_epoch);
        assert_eq!(system.cut(), cut);
        assert_eq!(save(system, tools), before);
    }

    #[test]
    fn file_refuses_bad_instance_sets_before_commit() {
        let mut system = build(power(Boot::Disc, Profile::Exact)).unwrap();
        let mut tools = system.x32cd_file_tools(1).unwrap();
        let bytes = save(&system, &mut tools);
        let key = Key {
            tag: *b"XCDL",
            path: *b"XCDL",
            kind: 1,
        };
        let range = chunk(&bytes, key).unwrap();
        let target = Time::md(210);
        let mut inspect = Inspect::trace(Silent, TableKind::Exact);
        assert_eq!(
            system.run_until(&mut inspect, target, &mut system.slot()),
            RunOutcome::Reached(target)
        );

        let mut corrupt = bytes.clone();
        let chunk = &mut corrupt[range.clone()];
        // The first field's value comes after its seven-byte field header.
        chunk[CHUNK_HEADER + 7] = u8::MAX;
        rewrite_checksum(chunk);
        assert_refused(
            &mut system,
            &mut tools,
            &corrupt,
            Error::Payload(key, top_state::StateError::InvalidScalar),
        );

        let mut missing = bytes.clone();
        missing.drain(range.clone());
        adjust_end_count(&mut missing, -1);
        assert_refused(&mut system, &mut tools, &missing, Error::Missing(key));

        let mut duplicate = bytes.clone();
        duplicate.splice(range.start..range.start, bytes[range].iter().copied());
        adjust_end_count(&mut duplicate, 1);
        assert_refused(&mut system, &mut tools, &duplicate, Error::Duplicate(key));
    }

    fn mode1_with_sram(
        profile: Profile,
        rom_marker: u8,
        battery: &[u8],
    ) -> Result<System<S32xCd>, CdLoadError> {
        let p = power(Boot::Disc, profile);
        let mut rom = vec![0; 0x400];
        rom[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0x00, 0, 0, 2, 0]);
        rom[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x00\x03");
        rom[0x3ff] = rom_marker;
        let program: [u16; 9] = [
            0x13fc, 1, 0x00a1, 0x30f1, // move.b #1,$a130f1 (enable SRAM)
            0x13fc, 0x00a5, 0x0020, 1,      // move.b #$a5,$200001
            0x60fe, // bra.s *
        ];
        for (dst, word) in rom[0x200..].chunks_exact_mut(2).zip(program) {
            dst.copy_from_slice(&word.to_be_bytes());
        }
        System::power_on_32xcd_mode1(
            S32xCdMode1Config {
                board: p.board,
                options: p.options,
                profile,
                firmware: p.firmware,
                discs: p.discs,
                inserted: None,
            },
            Image::from_raw(rom.into_boxed_slice()),
            Box::default(),
            &[],
            Some(battery),
            NonZeroU64::MIN,
        )
    }

    #[test]
    fn mode1_cart_save_and_bram_restore_independently() {
        let key = Key {
            tag: *b"MEM\x02",
            path: *b"CART",
            kind: 2,
        };
        for profile in [Profile::Exact, Profile::Play] {
            let mut s = mode1_with_sram(profile, 0, &[0x27, 0x53]).unwrap();
            assert_eq!(s.export_save(), [0x27, 0x53]);
            assert_eq!(s.x32cd_media(), (false, None, 1));
            assert!(s.x32cd_pcb_battery().is_none());
            s.import_cd_bram(&[0x42; crate::CD_BRAM_LEN]).unwrap();
            let generation = s.cd_bram_generation();
            let mut recovery = s.slot();
            let mut trace = Inspect::trace(Silent, TableKind::Exact);
            let mut reach = |s: &mut System<S32xCd>, edge| {
                let at = Time::md(edge);
                let outcome = match profile {
                    Profile::Exact => s.run_until(&mut trace, at, &mut recovery),
                    Profile::Play => s.run_until(&mut crate::Play, at, &mut recovery),
                };
                assert_eq!(outcome, RunOutcome::Reached(at));
            };
            let before_reset = 10_260;
            reach(&mut s, before_reset);
            assert_eq!(
                s.export_save(),
                [0xa5, 0x53],
                "{profile:?}, Main registers {:?}",
                s.machine.sys.md.main_registers()
            );
            assert_eq!(s.export_cd_bram(), [0x42; crate::CD_BRAM_LEN]);
            assert_eq!(s.cd_bram_generation(), generation);
            let mut slot = s.slot();
            s.save(&mut slot).unwrap();
            let mut tools = s.x32cd_file_tools(0).unwrap();
            let bytes = save(&s, &mut tools);

            assert_eq!(
                s.import_save(&[0x99]),
                Err(EditError::Rejected(CartError::SaveLength))
            );
            s.import_save(&[0x99, 0x76]).unwrap();
            assert_eq!(s.cd_bram_generation(), generation);
            s.import_cd_bram(&[0x64; crate::CD_BRAM_LEN]).unwrap();
            s.submit_soft_reset().unwrap();
            reach(&mut s, before_reset + 250);
            assert_eq!(s.export_save(), [0x99, 0x76]);
            assert_eq!(s.export_cd_bram(), [0x64; crate::CD_BRAM_LEN]);

            let range = chunk(&bytes, key).unwrap();
            let mut corrupt = bytes.clone();
            corrupt[range.end - 1] ^= 1;
            assert_refused(&mut s, &mut tools, &corrupt, Error::Checksum(key));
            s.load_x32cd_file(&bytes, &mut tools).unwrap();
            assert_eq!(s.export_save(), [0xa5, 0x53]);
            assert_eq!(s.export_cd_bram(), [0x42; crate::CD_BRAM_LEN]);
            assert_eq!(s.cd_bram_generation(), generation);
            s.import_save(&[0xfd, 0x1b]).unwrap();
            s.load(&mut slot).unwrap();
            assert_eq!(save(&s, &mut tools), bytes);

            let mut other = mode1_with_sram(profile, 1, &[0x13, 0x57]).unwrap();
            assert_refused(&mut other, &mut tools, &bytes, Error::Manifest(0));
        }
        assert!(matches!(
            mode1_with_sram(Profile::Exact, 0, &[0xff]),
            Err(CdLoadError::Md(MdLoadError::Cartridge(
                CartError::SaveLength
            )))
        ));
    }

    /// A machine left inside an unfinished run, as after a failed restore.
    fn unfinished() -> System<S32xCd> {
        let mut s = mode1_with_sram(Profile::Exact, 0, &[0x27, 0x53]).unwrap();
        let _ = s.access(&crate::md::OWNER_KEY).begin_pass();
        s
    }

    #[test]
    fn a_save_import_is_refused_inside_an_unfinished_run() {
        let mut s = unfinished();
        let epoch = s.debug_epoch();
        assert_eq!(
            s.import_save(&[0x99, 0x76]),
            Err(EditError::State(StateError::Provisional))
        );
        assert_eq!(s.export_save(), [0x27, 0x53]);
        assert_eq!(s.debug_epoch(), epoch);
    }

    #[test]
    fn a_bram_import_is_refused_inside_an_unfinished_run() {
        let mut s = unfinished();
        let (epoch, generation) = (s.debug_epoch(), s.cd_bram_generation());
        let before = s.export_cd_bram().to_vec();
        assert_eq!(
            s.import_cd_bram(&[0x42; crate::CD_BRAM_LEN]),
            Err(EditError::State(StateError::Provisional))
        );
        assert_eq!(s.export_cd_bram(), before);
        assert_eq!(
            (s.debug_epoch(), s.cd_bram_generation()),
            (epoch, generation)
        );
    }

    #[test]
    fn a_host_event_is_refused_inside_an_unfinished_run() {
        let mut s = unfinished();
        let admissions = s.history_stamp().admissions();
        assert_eq!(s.submit_soft_reset(), Err(crate::SubmitError::Invalid));
        assert_eq!(s.history_stamp().admissions(), admissions);
    }

    #[test]
    fn disc_pcb_battery_cannot_be_imported_as_native_cart_save_or_bram() {
        let p = power(Boot::Disc, Profile::Exact);
        let mut s = System::power_on_32xcd_pcb(
            p.board,
            p.options,
            p.profile,
            p.firmware,
            p.discs,
            p.inserted,
            NonZeroU64::MIN,
            crate::PcbConfig {
                capacity: crate::PcbCapacity::Mib4,
                slot: crate::PcbSlot::FIRST,
                write_protected: false,
            },
            Box::new([0xab, 0xcd]),
        )
        .unwrap();
        assert!(s.export_save().is_empty());
        assert_eq!(
            s.import_save(&[0x12, 0x34]),
            Err(EditError::Rejected(CartError::SaveLength))
        );
        s.import_cd_bram(&[0x34; crate::CD_BRAM_LEN]).unwrap();
        assert_eq!(&s.x32cd_pcb_battery().unwrap()[..2], &[0xab, 0xcd]);
        assert!(s.take_x32cd_pcb_writes().is_empty());
    }

    #[test]
    fn file_refuses_other_epoch_profile_and_disc_order() {
        let mut exact = build(power(Boot::Disc, Profile::Exact)).unwrap();
        let mut tools = exact.x32cd_file_tools(0).unwrap();
        let mut bytes = save(&exact, &mut tools);
        let mut play = build(power(Boot::Disc, Profile::Play)).unwrap();
        assert_refused(
            &mut play,
            &mut tools,
            &bytes,
            Error::Identity("32X CD profile"),
        );
        let play_bytes = save(&play, &mut tools);
        assert_eq!(
            play.load_x32cd_file(&play_bytes, &mut tools)
                .unwrap()
                .compatibility,
            file::Compatibility::Exact,
        );
        bytes[6..10].copy_from_slice(&(BEHAVIOUR_EPOCH - 1).to_be_bytes());
        assert_refused(
            &mut exact,
            &mut tools,
            &bytes,
            Error::Identity("32X CD behaviour epoch"),
        );

        let source = build(audio_power()).unwrap();
        let bytes = save(&source, &mut tools);
        let mut power = audio_power();
        power.discs.reverse();
        let mut other = build(power).unwrap();
        assert_refused(
            &mut other,
            &mut tools,
            &bytes,
            Error::Identity("Mega CD ordered disc set"),
        );
    }

    const FIRST_SECTOR: u64 = 80;
    const NEXT_SECTOR: u64 = FIRST_SECTOR + DriveClock::SECTOR_EDGES;

    fn audio_power() -> Power<'static> {
        let mut p = power(Boot::Disc, Profile::Exact);
        let mut bios = vec![0; crate::CD_BIOS_LEN];
        bios[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 4, 0]);
        bios[0x400..0x404].copy_from_slice(&[0x4e, 0x72, 0x27, 0]);
        p.firmware.cd = CdBios::new(
            bios.into(),
            CdRegion::Usa,
            CdModel::Model1,
            CdBiosStatus::Candidate,
        )
        .unwrap();
        p.discs = (1_u8..=2)
            .map(|member| {
                let mut sectors = vec![
                    CdSector {
                        raw: [0; 2352],
                        subcode: [0; 96]
                    };
                    153
                ];
                for (frame, value) in sectors[150..].iter_mut().zip([100_i16, 200, 300]) {
                    let value = value * i16::from(member);
                    for pair in frame.raw.chunks_exact_mut(4) {
                        pair[..2].copy_from_slice(&value.to_le_bytes());
                        pair[2..].copy_from_slice(&(-value).to_le_bytes());
                    }
                }
                CdToc::new(
                    Box::new([CdTrack {
                        start: 0,
                        index_one: 150,
                        data: false,
                    }]),
                    153,
                )
                .unwrap()
                .with_sectors(sectors.into())
                .unwrap()
                .with_fingerprint([member; 32])
            })
            .collect();
        p
    }

    #[derive(Default)]
    struct Cdda(Vec<(Time, [i16; 2])>);
    impl Observer for Cdda {
        type Reason = Infallible;
        const ENABLED: bool = true;
        const BUS_PROBES: u8 = top_bus::bus_probes::NONE;
        fn event(&mut self, _: u8, _: &Event) {}
        fn apply(&mut self, _: u16, _: &Apply) {}
        fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Infallible> {
            Flow::Continue
        }
        fn audio_stem(&mut self, stem: AudioStem, at: Time, pair: [i16; 2]) {
            if stem == AudioStem::McdCdda {
                self.0.push((at, pair));
            }
        }
    }

    impl Rewind for Cdda {
        type Mark = usize;
        fn mark(&mut self) -> usize {
            self.0.len()
        }
        fn rewind(&mut self, mark: &usize) {
            self.0.truncate(*mark);
        }
    }

    #[derive(Debug, Default, PartialEq, Eq)]
    struct Pcm(Vec<(u64, [i16; 2])>);
    impl crate::av::AudioSink for Pcm {
        fn push(&mut self, batch: crate::av::PcmBatch<'_>) {
            self.0.extend(
                batch
                    .frames
                    .iter()
                    .enumerate()
                    .map(|(i, &pair)| (batch.first + i as u64, pair)),
            );
        }
    }

    #[test]
    fn play_split_sh_charge_replays_file_and_rollback_at_the_same_cuts() {
        let mut p = power(Boot::Cartridge, Profile::Play);
        // Boot directly into a +6 cart word fetch. Both SHs finish their
        // four vector beats at 28 and pay the issue clock at 35.
        for rom in [
            p.firmware.adapter.master.as_mut_slice(),
            p.firmware.adapter.slave.as_mut_slice(),
        ] {
            rom[..8].copy_from_slice(&[2, 0, 0, 0, 6, 3, 0xf0, 0]);
        }
        let mut system = build(p).unwrap();
        let mut recovery = system.slot();
        let split = Time::md(42);
        assert_eq!(
            system.run_until(&mut crate::Play, split, &mut recovery),
            RunOutcome::Reached(split)
        );
        for chip in 0..2 {
            assert_eq!(system.machine.sys.slot.island.play_clock(chip), 77);
        }
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        let mut tools = system.x32cd_file_tools(0).unwrap();
        let bytes = save(&system, &mut tools);
        let mut replay = |s: &mut System<S32xCd>| {
            let mut pcm = Pcm::default();
            let mut hash = s.hash_tools();
            let hashes = [76, 77, 78, 10_260, 21_001].map(|edge| {
                let t = Time::md(edge);
                assert_eq!(
                    s.run_32xcd_video(&mut crate::Play, t, &mut recovery, &mut (), &mut pcm, None)
                        .0,
                    RunOutcome::Reached(t)
                );
                s.state_hash(&mut hash.0, &mut hash.1).unwrap()
            });
            assert!(!pcm.0.is_empty());
            (hashes, pcm)
        };
        let expected = replay(&mut system);
        system.load_x32cd_file(&bytes, &mut tools).unwrap();
        assert_eq!(replay(&mut system), expected);
        system.load(&mut slot).unwrap();
        assert_eq!(replay(&mut system), expected);
    }

    #[test]
    fn play_irq_return_inside_cd_grant_retains_effect_and_replays() {
        let mut p = crate::x32cd::tests::pending_links_power();
        p.profile = Profile::Play;
        let mut s = build(p).unwrap();
        let mut recovery = s.slot();
        let mut reach = |s: &mut System<S32xCd>, edge| {
            let t = Time::md(edge);
            assert_eq!(
                s.run_until(&mut crate::Play, t, &mut recovery),
                RunOutcome::Reached(t)
            );
        };
        for edge in (21..10_260).step_by(21) {
            reach(&mut s, edge);
            let Some(effect) = s.machine.sys.expansion.link.main_effect() else {
                continue;
            };
            if effect < edge + 2 {
                continue;
            }
            // A public cut promotes the open grant to forced. The X-only
            // exit between this cut and its effect must not lose the grant.
            s.machine.sys.slot.link.irq_edges[0] = Some(edge + 1);
            let mut tools = s.x32cd_file_tools(0).unwrap();
            let saved = save(&s, &mut tools);
            reach(&mut s, effect);
            assert_eq!(s.machine.sys.slot.link.irq_edges[0], None);
            assert_eq!(s.machine.sys.expansion.link.main_effect(), Some(effect));
            reach(&mut s, effect + 1);
            assert_eq!(s.machine.sys.expansion.link.main_effect(), None);
            let expected = save(&s, &mut tools);
            s.load_x32cd_file(&saved, &mut tools).unwrap();
            reach(&mut s, effect);
            reach(&mut s, effect + 1);
            assert_eq!(save(&s, &mut tools), expected);
            return;
        }
        panic!("no CD grant in first line");
    }

    #[test]
    fn file_replays_cdda_sector_edge_from_the_swapped_disc() {
        let mut source = build(audio_power()).unwrap();
        let m = &mut source.machine.sys;
        m.expansion.island.swap_test_disc(&m.config.cd, 1);
        m.expansion.island.seed_test_audio_seek(150, FIRST_SECTOR);
        let cut = Time::drive(NEXT_SECTOR);
        let end = Time::drive(NEXT_SECTOR + 4 * DriveClock::SAMPLE_EDGES + 1);
        let mut inspect = Inspect::trace(Cdda::default(), TableKind::Exact);
        let mut slot = source.slot();
        assert_eq!(
            source.run_until(&mut inspect, cut, &mut slot),
            RunOutcome::Reached(cut)
        );
        assert_eq!(source.machine.sys.md.cdda_input().held(), [200, -200]);
        let mut tools = source.x32cd_file_tools(0).unwrap();
        let bytes = save(&source, &mut tools);

        let mut target =
            System::power_on_32xcd(audio_power(), NonZeroU64::new(2).unwrap()).unwrap();
        let report = target.load_x32cd_file(&bytes, &mut tools).unwrap();
        assert_eq!(report.compatibility, file::Compatibility::Exact);
        assert!(!report.tainted);
        assert_eq!(target.cut(), cut);
        assert_eq!(save(&target, &mut tools), bytes);
        inspect.obs.0.clear();
        let mut pcm = Pcm::default();
        assert_eq!(
            source
                .run_32xcd_video(&mut inspect, end, &mut slot, &mut (), &mut pcm, None)
                .0,
            RunOutcome::Reached(end)
        );
        let expected = inspect.obs.0;
        assert_eq!(expected.first(), Some(&(cut, [400, -400])));
        let mut replay = Inspect::trace(Cdda::default(), TableKind::Exact);
        let mut replay_pcm = Pcm::default();
        assert_eq!(
            target
                .run_32xcd_video(
                    &mut replay,
                    end,
                    &mut target.slot(),
                    &mut (),
                    &mut replay_pcm,
                    None,
                )
                .0,
            RunOutcome::Reached(end)
        );
        assert_eq!(replay.obs.0, expected);
        assert!(!pcm.0.is_empty());
        assert_eq!(replay_pcm, pcm);
        assert_eq!(save(&target, &mut tools), save(&source, &mut tools));
    }
}
