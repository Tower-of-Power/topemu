// SPDX-License-Identifier: MPL-2.0
//! Host/runtime factory for MSU-MD Mode 1 (`MdCd`) sessions and the
//! `RuntimeSession` bridge that runs them on the core thread.
//!
//! Construction is fail-closed and transactional at this boundary: the
//! disc is fully imported, the regional BIOS is validated, and the core
//! machine is built before any session exists. A failure therefore
//! leaves any running session untouched; callers only replace their
//! session after this returns `Ok`.
use std::{
    fmt::Write as _,
    fs, io,
    io::Read as _,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use top_host_api::{CoreSession, PortSet, StateError};
use top_session::{Format, MdSettings, NativeSession, WriteAck};

use crate::{RuntimeSession, firmware};

/// Admitted disc-boot firmware and an empty or prepared disc set. BRAM is checked before a
/// replacement session is published and persisted through the regional store.
#[derive(Clone)]
pub struct NoDiscMedia {
    settings: MdSettings,
    bios: top_core::CdBios,
    strict: bool,
    discs: Vec<top_core::CdToc>,
    titles: Vec<String>,
    inserted: Option<u32>,
    disc_notes: Vec<String>,
    pub name: String,
    pub model: Option<firmware::CdClass>,
}

impl NoDiscMedia {
    #[must_use]
    pub fn diagnostic_discs(&self) -> &[top_core::CdToc] {
        &self.discs
    }

    #[must_use]
    pub fn bios_identity(&self) -> top_core::CdBiosIdentity {
        self.bios.identity()
    }

    /// Validate the BIOS before touching the running session.
    /// # Errors
    /// Reports an invalid region, BIOS or refused `LaserActive` image.
    pub fn prepare(settings: &MdSettings, path: &Path, strict: bool) -> io::Result<Self> {
        let region = settings.cd_region().ok_or_else(|| {
            io::Error::other("The selected machine region has no Mega CD BIOS slot.")
        })?;
        let (bios, dump) = firmware::cd_bios(path, region)?;
        Ok(Self {
            settings: settings.clone(),
            bios,
            strict,
            discs: Vec::new(),
            titles: Vec::new(),
            inserted: None,
            disc_notes: Vec::new(),
            name: dump.revision().map_or_else(
                || format!("Unrecognized BIOS {}", &dump.sha1[..8]),
                str::to_owned,
            ),
            model: dump.cd_revision().map(|cd| cd.model),
        })
    }

    /// Prepare an ordered disc set through the common container importer.
    /// No running machine is mutated; cancellation/refusal leaves it intact.
    /// # Errors
    /// Reports playlist, discovery or disc-import failures.
    pub fn with_discs(
        self,
        path: &Path,
        options: &top_content::ImportOptions<'_>,
        streaming: &top_content::StreamOptions,
    ) -> io::Result<Self> {
        self.with_prepared_discs(path, options, streaming, None)
    }

    /// Use the selected image already imported by the family resolver.
    /// Numbered siblings and playlists follow the same Sega disc-set rules.
    ///
    /// # Errors
    /// Reports playlist, discovery or disc-import failures.
    pub fn with_prepared_discs(
        mut self,
        path: &Path,
        options: &top_content::ImportOptions<'_>,
        streaming: &top_content::StreamOptions,
        mut prepared: Option<top_content::ResidentDisc>,
    ) -> io::Result<Self> {
        let paths = disc_set_paths(path)?;
        let selected = if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("bin"))
        {
            fs::canonicalize(
                companion_cue(path)?.ok_or_else(|| io::Error::other("Raw BIN needs a CUE."))?,
            )?
        } else {
            fs::canonicalize(path)?
        };
        let initial = paths.iter().position(|p| *p == selected).unwrap_or(0);
        self.disc_notes.clear();
        let mut discs = Vec::with_capacity(paths.len());
        let mut titles = Vec::with_capacity(paths.len());
        for path in paths {
            let disc = if let Some(disc) = prepared.take_if(|_| path == selected) {
                disc
            } else {
                top_content::stream_disc(&path, options, streaming)
                    .map_err(|e| io::Error::other(format!("{}: {e}", path.display())))?
            };
            let (toc, manifest) = disc.into_parts();
            discs.push(toc);
            self.disc_notes.push(format!(
                "{}: {}",
                path.display(),
                manifest.provenance.source_status
            ));
            self.disc_notes.extend(manifest.provenance.warnings);
            titles.push(
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        self.inserted = u32::try_from(initial).ok();
        self.discs = discs;
        self.titles = titles;
        Ok(self)
    }

    #[must_use]
    pub fn disc_titles(&self) -> &[String] {
        &self.titles
    }

    #[must_use]
    pub fn has_discs(&self) -> bool {
        !self.discs.is_empty()
    }

    #[must_use]
    pub fn region(&self) -> top_core::CdRegion {
        self.bios.identity().region
    }

    #[must_use]
    pub fn short_status(&self) -> String {
        format!(
            "{} · {}",
            self.inserted
                .and_then(|i| self.titles.get(i as usize))
                .map_or("No disc", String::as_str),
            self.name
        )
    }

    #[must_use]
    pub fn status(&self) -> String {
        let id = self.bios.identity();
        let class = match self.model {
            Some(firmware::CdClass::Model1) => " · Model 1",
            Some(firmware::CdClass::Model2) => " · Model 2 BIOS on Model 1 hardware",
            Some(firmware::CdClass::Cdx) => " · CDX / Multi-Mega BIOS on Model 1 hardware",
            Some(firmware::CdClass::WonderMega) => " · WonderMega BIOS on Model 1 hardware",
            Some(firmware::CdClass::WonderMega2) => {
                " · WonderMega M2 / X'Eye BIOS on Model 1 hardware"
            }
            Some(firmware::CdClass::LaserActive) | None => "",
        };
        let verified = if self.model.is_some() {
            " · Verified"
        } else {
            ""
        };
        format!(
            "Mega CD · {:?} · {} · {}{class}{verified}{}{}",
            id.region,
            if self.has_discs() {
                self.titles.join(" / ")
            } else {
                "No disc".into()
            },
            self.name,
            if self.strict {
                " · Strict profile"
            } else {
                ""
            },
            if self.disc_notes.is_empty() {
                String::new()
            } else {
                format!("\n{}", self.disc_notes.join("\n"))
            }
        )
    }

    #[must_use]
    pub fn launch_line(&self) -> String {
        let id = self.bios.identity();
        let mut hash = String::new();
        for byte in id.sha256 {
            write!(hash, "{byte:02x}").expect("writing to a string");
        }
        format!(
            "top: mega-cd {} bios={hash} ({:?}, {}, {:?}) profile={}",
            if self.has_discs() {
                "disc-boot"
            } else {
                "no-disc"
            },
            id.region,
            self.model.map_or("Unknown", firmware::CdClass::label),
            id.status,
            if self.strict {
                "strict"
            } else {
                top_core::CD_BOOT_NONSTRICT_PROFILE
            }
        )
    }

    /// Validate the regional raw BRAM image, without creating an absent file.
    /// # Errors
    /// Reports unreadable files and incorrect lengths.
    pub fn check_bram(path: &Path) -> io::Result<Option<Vec<u8>>> {
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let wrong_length = |actual| {
            io::Error::other(format!(
                "{} is {actual} bytes; Mega CD backup RAM must be 8,192 bytes.",
                path.display()
            ))
        };
        let actual = file.metadata()?.len();
        if actual != top_core::CD_BRAM_LEN as u64 {
            return Err(wrong_length(actual));
        }
        let mut bytes = Vec::with_capacity(top_core::CD_BRAM_LEN);
        file.take(top_core::CD_BRAM_LEN as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() != top_core::CD_BRAM_LEN {
            return Err(wrong_length(bytes.len() as u64));
        }
        Ok(Some(bytes))
    }

    /// Construct the validated no-disc machine.
    /// # Errors
    /// Reports core construction errors.
    pub fn session(&self, bram: Option<&[u8]>) -> io::Result<NativeSession<top_core::MdCd>> {
        let mut session = self
            .settings
            .load_disc_set(
                self.bios.clone(),
                self.strict,
                NonZeroU64::MIN,
                self.discs.clone(),
                self.inserted,
            )
            .map_err(|e| {
                io::Error::other(format!(
                    "The Mega CD couldn't start with this BIOS ({e:?})."
                ))
            })?;
        if let Some(bram) = bram {
            session
                .load_initial_cd_bram(bram)
                .map_err(|e| io::Error::other(format!("Invalid backup RAM: {e:?}")))?;
        }
        Ok(session)
    }
}

/// Discover an ordered set. M3U order is authoritative; Disc N names sort numerically.
/// Paths are host metadata; only normalized fingerprints enter machine identity.
/// # Errors
/// Refuses empty playlists, nested playlists, duplicate members and unreadable directories.
pub fn disc_set_paths(path: &Path) -> io::Result<Vec<PathBuf>> {
    let extension =
        |p: &Path, ext: &str| p.extension().is_some_and(|s| s.eq_ignore_ascii_case(ext));
    if extension(path, "bin") {
        let cue = companion_cue(path)?.ok_or_else(|| {
            io::Error::other(format!("{} needs a same-stem CUE.", path.display()))
        })?;
        return disc_set_paths(&cue);
    }
    let mut paths = if extension(path, "m3u") {
        if fs::metadata(path)?.len() > 1024 * 1024 {
            return Err(io::Error::other("Disc playlist exceeds 1 MiB."));
        }
        let text = fs::read_to_string(path)?;
        let parent = path.parent().unwrap_or(Path::new("."));
        text.trim_start_matches('\u{feff}')
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
            .map(|s| parent.join(s))
            .collect::<Vec<_>>()
    } else if let Some((prefix, suffix, _)) = disc_number(path) {
        let mut members = Vec::new();
        for entry in fs::read_dir(path.parent().unwrap_or(Path::new(".")))? {
            let entry = entry?;
            let candidate = entry.path();
            if entry.file_type()?.is_file()
                && let Some((a, b, n)) = disc_number(&candidate)
                && a == prefix
                && b == suffix
                && ["cue", "iso", "chd"]
                    .iter()
                    .any(|e| extension(&candidate, e))
            {
                members.push((n, candidate));
            }
        }
        members.sort_by_key(|(n, p)| {
            let preferred = path
                .extension()
                .is_some_and(|e| p.extension().is_some_and(|c| e.eq_ignore_ascii_case(c)));
            let rank = if extension(p, "chd") {
                0
            } else if extension(p, "cue") {
                1
            } else {
                2
            };
            (*n, !preferred, rank, p.clone())
        });
        members.dedup_by_key(|(n, _)| *n);
        members.into_iter().map(|(_, p)| p).collect()
    } else {
        vec![path.to_owned()]
    };
    if paths.is_empty() || paths.len() > 99 {
        return Err(io::Error::other("A disc set needs 1–99 members."));
    }
    let mut seen = std::collections::HashSet::new();
    for member in &mut paths {
        if extension(member, "m3u") {
            return Err(io::Error::other("Nested disc playlists are unsupported."));
        }
        // A raw BIN needs its CUE to describe track layout and audio/data kind.
        if extension(member, "bin") {
            *member = companion_cue(member)?.ok_or_else(|| {
                io::Error::other(format!("{} needs a same-stem CUE.", member.display()))
            })?;
        }
        *member = fs::canonicalize(&member)?;
        if !seen.insert(member.clone()) {
            return Err(io::Error::other("Duplicate disc playlist member."));
        }
    }
    Ok(paths)
}

fn disc_number(path: &Path) -> Option<(String, String, u32)> {
    let name = path.file_stem()?.to_str()?;
    let start = name.to_ascii_lowercase().find("(disc ")?;
    let rest = &name[start + 6..];
    let end = rest.find(')')?;
    let number: u32 = rest[..end].parse().ok()?;
    (number != 0).then(|| (name[..start].to_owned(), rest[end + 1..].to_owned(), number))
}

/// Stable regional persistence stem shared by Mode 1 and no-disc sessions.
#[must_use]
pub const fn cd_region_key(region: top_core::CdRegion) -> &'static str {
    match region {
        top_core::CdRegion::Japan => "japan",
        top_core::CdRegion::Usa => "usa",
        top_core::CdRegion::Europe => "europe",
    }
}

/// Inputs for one Mode 1 launch. `cue` is explicit; use
/// [`companion_cue`] to discover a same-stem companion first.
pub struct MdCdLaunch<'a> {
    pub settings: &'a MdSettings,
    pub rom: &'a [u8],
    pub format: Format,
    pub tmss: Box<[u8]>,
    pub svp_path: Option<&'a Path>,
    pub save: Option<&'a [u8]>,
    pub cue: &'a Path,
    pub streaming: &'a top_content::StreamOptions,
    pub bios: &'a Path,
    pub instance: NonZeroU64,
}

/// CUE paths recorded by an existing library scan. Launch discovery itself
/// does not enumerate the directory.
#[derive(Default)]
pub struct Companions(std::collections::HashSet<PathBuf>);

impl Companions {
    /// Record a regular file from an existing library directory listing.
    pub fn record(&mut self, path: &Path) {
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cue"))
        {
            self.0.insert(path.to_owned());
        }
    }

    /// Use the same direct names and precedence as launch discovery.
    /// # Errors
    /// Reports failure to inspect a direct candidate on a cache miss.
    pub fn get(&self, rom: &Path) -> io::Result<Option<PathBuf>> {
        if let Some(path) = ["cue", "CUE"]
            .into_iter()
            .map(|ext| rom.with_extension(ext))
            .find(|path| self.0.contains(path))
        {
            return Ok(Some(path));
        }
        // Let the filesystem resolve case on macOS/Windows as launch does.
        // This probes only the two direct names, never the directory.
        companion_cue(rom)
    }
}

/// Check only the cartridge's direct `.cue` and `.CUE` paths, in that order.
/// No directory listing, unrelated-file reads, or recursive search occurs.
/// # Errors
/// Reports failure to inspect one of the direct candidate paths.
pub fn companion_cue(rom: &Path) -> io::Result<Option<PathBuf>> {
    for ext in ["cue", "CUE"] {
        let path = rom.with_extension(ext);
        match fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => return Ok(Some(path)),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

/// A ready native session and the provenance of the mounted sectors.
pub struct PreparedMdCd {
    pub session: NativeSession<top_core::MdCd>,
    pub manifest: top_content::DiscManifest,
}

/// Import the disc, validate the regional BIOS and build a Mode 1
/// session under `msu-md-physical-nonstrict-v6`. No partial session is
/// published on failure.
///
/// # Errors
/// Reports the disc import, BIOS or core construction refusal.
pub fn build_mdcd_session(launch: MdCdLaunch<'_>) -> io::Result<PreparedMdCd> {
    let media = MdCdMedia::import(
        launch.settings,
        launch.cue,
        launch.bios,
        &top_content::ImportOptions::new(),
        launch.streaming,
    )?;
    let session = media.session(CartridgeLaunch {
        settings: launch.settings,
        rom: launch.rom,
        format: launch.format,
        tmss: launch.tmss,
        svp_path: launch.svp_path,
        save: launch.save,
        instance: launch.instance,
    })?;
    Ok(PreparedMdCd {
        session,
        manifest: media.manifest,
    })
}

/// Cartridge inputs applied after import, including the latest flushed save.
pub struct CartridgeLaunch<'a> {
    pub settings: &'a MdSettings,
    pub rom: &'a [u8],
    pub format: Format,
    pub tmss: Box<[u8]>,
    pub svp_path: Option<&'a Path>,
    pub save: Option<&'a [u8]>,
    pub instance: NonZeroU64,
}

pub use top_core::CdToc;

/// Immutable admitted media shared by headless and desktop starts.
pub struct MdCdMedia {
    pub bios_name: String,
    toc: top_core::CdToc,
    bios: top_core::CdBios,
    pub manifest: top_content::DiscManifest,
}

impl MdCdMedia {
    #[must_use]
    pub fn toc(&self) -> &CdToc {
        &self.toc
    }

    #[must_use]
    pub fn bios_identity(&self) -> top_core::CdBiosIdentity {
        self.bios.identity()
    }

    /// Regional persistence identity of the admitted BIOS.
    #[must_use]
    pub fn region(&self) -> top_core::CdRegion {
        self.bios.identity().region
    }

    /// # Errors
    /// Reports an unresolved regional BIOS, import refusal or cancellation.
    pub fn import(
        settings: &MdSettings,
        cue: &Path,
        bios: &Path,
        options: &top_content::ImportOptions<'_>,
        streaming: &top_content::StreamOptions,
    ) -> io::Result<Self> {
        let region = settings.cd_region().ok_or_else(|| {
            io::Error::other("The selected machine region has no Mega CD BIOS slot.")
        })?;
        let (bios, dump) = firmware::cd_bios(bios, region).map_err(|e| {
            io::Error::other(format!("{region:?} Mega CD BIOS ({}): {e}", bios.display()))
        })?;
        let disc = top_content::stream_disc(cue, options, streaming)
            .map_err(|error| io::Error::other(format!("Disc import failed: {error}")))?;
        let (toc, manifest) = disc.into_parts();
        Ok(Self {
            toc,
            bios,
            bios_name: dump
                .revision()
                .unwrap_or("Unrecognized Mega CD BIOS")
                .into(),
            manifest,
        })
    }

    /// # Errors
    /// Reports cartridge, firmware, save or Mode 1 construction errors.
    pub fn session(
        &self,
        launch: CartridgeLaunch<'_>,
    ) -> io::Result<NativeSession<top_core::MdCd>> {
        let load = |tmss, irom: &[u8]| {
            launch.settings.load_mode1(top_session::Mode1Content {
                bytes: launch.rom,
                format: launch.format,
                tmss,
                irom,
                bios: self.bios.clone(),
                toc: self.toc.clone(),
                instance: launch.instance,
                save: launch.save,
            })
        };
        let mut result = load(launch.tmss.clone(), &[]);
        let needs_svp = matches!(
            result,
            Err(top_core::CdLoadError::Md(
                top_core::MdLoadError::SvpIromMissing
            ))
        ) || result
            .as_ref()
            .is_ok_and(NativeSession::using_svp_cartridge_boot);
        if needs_svp && let Some(path) = launch.svp_path {
            result = load(launch.tmss, &firmware::Slot::Svp.read(path)?);
        }
        result.map_err(|error| io::Error::other(format!("Mode 1 launch refused: {error:?}")))
    }
}

impl RuntimeSession for NativeSession<top_core::MdCd> {
    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.behaviour_epoch())
    }
    fn set_profiling(&mut self, hooks: Option<crate::performance::Callbacks>) {
        top_session::NativeSession::<top_core::MdCd>::set_profiling(self, hooks);
    }

    fn cd_tray(&mut self) -> Option<crate::CdTrayStatus> {
        use top_host_api::MediaControl;
        self.is_cd_boot()
            .then(|| {
                crate::CdTrayStatus::new(self.ejected(), self.image_count(), self.image_index())
            })
            .flatten()
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> top_host_api::Time {
        self.cut()
    }

    fn frame_digests(&mut self) -> Option<top_session::FrameDigests> {
        self.digests()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.ticks_per_second()
    }

    fn slot_ready(&self) -> bool {
        self.slot_ready()
    }

    fn port_one_device(&self) -> Option<u32> {
        PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        PortSet::device(self, 1)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(u32::from(self.active_video_lines()))
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.save_slot(label)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), top_session::GuardError> {
        self.load_slot(bytes)
            .map(|_| ())
            .map_err(top_session::GuardError::Load)
    }

    fn undo_user_load(&mut self) -> Result<(), StateError> {
        self.undo_load()
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        NativeSession::<top_core::MdCd>::set_integrity_mode(self, enabled)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.integrity_mode(), self.outside_writes() != 0)
    }

    fn export_cd_bram(&self) -> Option<&[u8]> {
        Some(NativeSession::<top_core::MdCd>::export_cd_bram(self))
    }

    fn import_cd_bram(&mut self, bytes: &[u8]) -> Result<(), top_host_api::DebugError> {
        NativeSession::<top_core::MdCd>::import_cd_bram(self, bytes)
    }

    fn cd_bram_write(&mut self) -> Option<(u64, Vec<u8>, bool)> {
        let store = top_session::SaveStoreId::CdBram;
        let write = self.save_store_write(store)?.clone();
        let mut image = self.persisted_save_store(store).to_vec();
        for page in write.pages() {
            image[page.offset..page.offset + page.bytes.len()].copy_from_slice(&page.bytes);
        }
        Some((write.id(), image, write.backup_before_write()))
    }

    fn acknowledge_cd_bram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_save_store(top_session::SaveStoreId::CdBram, id, ack);
    }

    fn save_ram_write(&mut self) -> Option<(u64, Vec<u8>)> {
        let write = self.save_write()?.clone();
        let mut image = self.persisted_save().to_vec();
        for page in write.pages() {
            image[page.offset..page.offset + page.bytes.len()].copy_from_slice(&page.bytes);
        }
        Some((write.id(), image))
    }

    fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_save(id, ack);
    }
}

#[cfg(test)]
mod no_disc_status_tests {
    use super::*;

    #[test]
    fn status_uses_reviewed_short_and_detailed_wording() {
        let bios = top_core::CdBios::new(
            vec![0; top_core::CD_BIOS_LEN].into_boxed_slice(),
            top_core::CdRegion::Usa,
            top_core::CdModel::Model1,
            top_core::CdBiosStatus::Verified,
        )
        .unwrap();
        let mut media = NoDiscMedia {
            settings: MdSettings::default(),
            bios,
            strict: false,
            discs: Vec::new(),
            titles: Vec::new(),
            inserted: None,
            disc_notes: Vec::new(),
            name: "Sega CD (USA) (Rev B)".into(),
            model: Some(firmware::CdClass::Model1),
        };
        assert_eq!(media.short_status(), "No disc · Sega CD (USA) (Rev B)");
        media.model = Some(firmware::CdClass::Model2);
        media.strict = true;
        assert!(
            media
                .status()
                .ends_with("Model 2 BIOS on Model 1 hardware · Verified · Strict profile")
        );
        media.name = "Unrecognized BIOS 67dfd19f".into();
        media.model = None;
        assert!(!media.status().contains("Unknown model"));
        assert!(!media.status().contains("Candidate"));
        assert_eq!(media.short_status(), "No disc · Unrecognized BIOS 67dfd19f");
    }
}

#[cfg(test)]
mod disc_set_tests {
    use super::*;

    #[test]
    fn alternate_formats_prefer_opened_extension_then_chd_cue_iso() {
        let temp = tempfile::tempdir().unwrap();
        for (n, extensions) in [
            (1, vec!["cue", "chd", "iso"]),
            (2, vec!["cue", "chd"]),
            (3, vec!["cue", "iso"]),
        ] {
            for ext in extensions {
                fs::write(temp.path().join(format!("Game (Disc {n}).{ext}")), []).unwrap();
            }
        }
        for (opened, expected) in [
            ("iso", ["iso", "chd", "iso"]),
            ("chd", ["chd", "chd", "cue"]),
            ("cue", ["cue", "cue", "cue"]),
        ] {
            let paths =
                disc_set_paths(&temp.path().join(format!("Game (Disc 1).{opened}"))).unwrap();
            assert_eq!(paths.len(), 3);
            for (p, ext) in paths.iter().zip(expected) {
                assert_eq!(p.extension().unwrap(), ext);
            }
        }
        // A raw BIN opens its CUE layout, and should prefer that representation.
        let bin = temp.path().join("Game (Disc 2).bin");
        fs::write(&bin, []).unwrap();
        let paths = disc_set_paths(&bin).unwrap();
        assert!(paths.iter().all(|p| p.extension().unwrap() == "cue"));
    }

    #[test]
    fn playlists_preserve_order_and_disc_number_discovery_is_numeric() {
        let temp = tempfile::tempdir().unwrap();
        for name in [
            "Game (Disc 1).cue",
            "Game (Disc 2).iso",
            "Game (Disc 10).chd",
            "Other (Disc 3).cue",
        ] {
            fs::write(temp.path().join(name), []).unwrap();
        }
        let expected = [
            "Game (Disc 1).cue",
            "Game (Disc 2).iso",
            "Game (Disc 10).chd",
        ]
        .map(|s| fs::canonicalize(temp.path().join(s)).unwrap());
        assert_eq!(
            disc_set_paths(&temp.path().join("Game (Disc 2).iso")).unwrap(),
            expected
        );
        let m3u = temp.path().join("Game.m3u");
        fs::write(
            &m3u,
            "\u{feff}#EXTM3U\nGame (Disc 2).iso\n\nGame (Disc 1).cue\n",
        )
        .unwrap();
        assert_eq!(
            disc_set_paths(&m3u).unwrap(),
            [expected[1].clone(), expected[0].clone()]
        );
        for invalid in [
            "# empty\n",
            "Game.m3u\n",
            "Game (Disc 1).cue\nGame (Disc 1).cue\n",
            "missing.cue\n",
        ] {
            fs::write(&m3u, invalid).unwrap();
            assert!(disc_set_paths(&m3u).is_err());
        }
    }
}
