// SPDX-License-Identifier: MPL-2.0
//! The session thread retains the process handle. Only the worker touches
//! the pipes, so the same deadline covers a full pipe and a silent child.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

use crate::{Fault, Launch, wire};

const MAX_MEDIA_SLOTS: usize = 16;
const MAX_MEDIA_VALUE_LEN: usize = 4096;

/// Standard MAME image device slot stems (brief and full instance names).
/// Disjoint from all MAME global CLI options so `media` cannot smuggle
/// arbitrary command-line overrides (ADR-0079).
const MEDIA_SLOT_STEMS: &[&str] = &[
    "bitb",
    "bitbanger",
    "cart",
    "cartridge",
    "cass",
    "cassette",
    "cdrm",
    "cdrom",
    "cyln",
    "cylinder",
    "dump",
    "flop",
    "floppydisk",
    "hard",
    "harddisk",
    "magt",
    "magtape",
    "memc",
    "memcard",
    "midiin",
    "midiout",
    "min",
    "mout",
    "parl",
    "parallel",
    "pcrd",
    "punchcard",
    "prin",
    "printout",
    "ptap",
    "punchtape",
    "quik",
    "quickload",
    "rom",
    "romimage",
    "sasi",
    "sasihd",
    "serl",
    "serial",
    "snapshot",
];

const FIXED_FLAGS: &[&str] = &[
    "-noreadconfig",
    "-noautosave",
    "-skip_gameinfo",
    "-nothrottle",
    "-noautoframeskip",
    "-frameskip",
    "0",
    "-video",
    "none",
    "-snapview",
    "native",
    "-nosnapbilinear",
    "-sound",
    "none",
    "-samplerate",
    "48000",
    "-plugins",
    "-pluginspath",
    ".",
    "-inipath",
    ".",
    "-homepath",
    ".",
    "-cfg_directory",
    "cfg",
    "-nvram_directory",
    "nvram",
    "-input_directory",
    "inp",
    "-state_directory",
    "sta",
    "-snapshot_directory",
    "snap",
    "-diff_directory",
    "diff",
    "-keyboardprovider",
    "none",
    "-joystickprovider",
    "none",
    "-mouseprovider",
    "none",
    "-lightgunprovider",
    "none",
];

fn valid_media_slot(slot: &str) -> bool {
    if slot.is_empty()
        || !slot
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        return false;
    }
    let split = slot
        .bytes()
        .position(|b| b.is_ascii_digit())
        .unwrap_or(slot.len());
    let (stem, suffix) = slot.split_at(split);
    if !MEDIA_SLOT_STEMS.contains(&stem) {
        return false;
    }
    if suffix.is_empty() {
        return true;
    }
    suffix.len() <= 2 && suffix.bytes().all(|b| b.is_ascii_digit()) && !suffix.starts_with('0')
}

fn valid_media_value(value: &str) -> bool {
    if value.is_empty()
        || value.len() > MAX_MEDIA_VALUE_LEN
        || value.trim() != value
        || value.starts_with('-')
        || value.starts_with('.')
        || value.contains('\\')
        || value.chars().any(char::is_control)
    {
        return false;
    }
    !Path::new(value)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
}

/// Validate a map of MAME media slots (`cart`, `flop1`, `cass`, `quik`, ...)
/// to local file paths or softlist item names.
///
/// # Errors
/// Returns [`Fault::Configuration`] if any slot name is not an allowed MAME
/// media slot or any value could inject a CLI flag, control character or
/// parent-directory traversal.
pub fn validate_media(media: &BTreeMap<String, String>) -> Result<(), Fault> {
    if media.len() > MAX_MEDIA_SLOTS {
        return Err(Fault::Configuration);
    }
    for (slot, value) in media {
        if !valid_media_slot(slot) || !valid_media_value(value) {
            return Err(Fault::Configuration);
        }
    }
    Ok(())
}

// MAME parses slots and global options in the same namespace. Allow only
// known slot roots, never arbitrary identifiers or bare aliases like -joy.
fn slot_root(root: &str) -> bool {
    if matches!(
        root,
        "exp" | "expansion" | "user" | "userport" | "rs232" | "centronics" | "gameio"
    ) {
        return true;
    }
    let stem = root.trim_end_matches(|c: char| c.is_ascii_digit());
    let index = &root[stem.len()..];
    matches!(
        stem,
        "joy" | "joyport" | "ctrl" | "port" | "slot" | "sl" | "iec"
    ) && (1..=2).contains(&index.len())
        && !index.starts_with('0')
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Check device selections independently of the chosen driver's inventory.
///
/// # Errors
/// Returns [`Fault::Configuration`] for unsupported slot names, media
/// conflicts, malformed device names or an oversized request.
pub fn validate_slots(
    slots: &BTreeMap<String, String>,
    media: &BTreeMap<String, String>,
) -> Result<(), Fault> {
    if slots.len() > 16 {
        return Err(Fault::Configuration);
    }
    for (slot, device) in slots {
        let mut parts = slot.split(':');
        if slot.len() > 255
            || !parts.next().is_some_and(slot_root)
            || !parts.all(identifier)
            || media.contains_key(slot)
            || device.len() > 255
            || !identifier(device)
        {
            return Err(Fault::Configuration);
        }
    }
    Ok(())
}

pub(crate) fn command_args(launch: &Launch, roms: &Path) -> Result<Vec<OsString>, Fault> {
    validate_media(&launch.media)?;
    validate_slots(&launch.slots, &launch.media)?;
    let pairs = launch.media.len() + launch.slots.len();
    let mut args = Vec::with_capacity(3 + pairs * 2 + FIXED_FLAGS.len());
    args.push(OsString::from(&launch.system));
    args.push(OsString::from("-rompath"));
    args.push(roms.as_os_str().to_owned());
    for (slot, value) in launch.media.iter().chain(&launch.slots) {
        args.push(OsString::from(format!("-{slot}")));
        args.push(OsString::from(value));
    }
    args.extend(FIXED_FLAGS.iter().map(OsString::from));
    Ok(args)
}

struct PrivateDir(PathBuf);

impl PrivateDir {
    #[cfg(unix)]
    fn create(generation: u64) -> Result<Self, Fault> {
        use std::os::unix::fs::DirBuilderExt;

        let path = std::env::temp_dir().join(format!("top-mame-{generation:016x}"));
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }

    #[cfg(not(unix))]
    fn create(_: u64) -> Result<Self, Fault> {
        Err(Fault::Unavailable)
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) struct Peer {
    child: Child,
    requests: Option<Sender<(Vec<u8>, usize)>>,
    replies: Receiver<Result<Vec<u8>, Fault>>,
    timeout: Duration,
    generation: u64,
    sequence: u64,
    _directory: PrivateDir,
}

impl Peer {
    pub fn spawn(launch: &Launch) -> Result<Self, Fault> {
        if !cfg!(all(unix, target_endian = "little")) {
            return Err(Fault::Unavailable);
        }
        let mut bytes = [0; 8];
        fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
        // Lua integers are signed.
        let generation = u64::from_le_bytes(bytes) >> 1;
        let directory = PrivateDir::create(generation)?;
        fs::write(directory.0.join("boot.lua"), crate::BOOTSTRAP)?;
        fs::create_dir_all(directory.0.join("sta").join(&launch.system))?;
        let roms = launch.rom_path.canonicalize()?;
        if !roms.is_dir() || roms.to_string_lossy().contains([';', '$']) {
            return Err(Fault::Configuration);
        }
        let args = command_args(launch, &roms)?;
        // Move the pipes to inherited descriptors before MAME starts. Its
        // own stdio (including hard-reset summaries) cannot reach MS01.
        // The script is constant. Paths and flags are separate arguments,
        // and exec preserves the PID the watchdog owns.
        let child = Command::new("/bin/sh")
            .args([
                "-c",
                r#"exec 3<&0 4>&1 </dev/null >/dev/null && exec "$@""#,
                "mame-pipes",
            ])
            .arg(launch.executable.canonicalize()?)
            .current_dir(&directory.0)
            // SDL starts its video even with `-video none`, and fails on a
            // machine without a display. Its dummy driver opens no window.
            .env("SDL_VIDEODRIVER", "dummy")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (send, requests) = mpsc::channel::<(Vec<u8>, usize)>();
        let (replies, receive) = mpsc::channel();
        let mut peer = Self {
            child,
            requests: Some(send),
            replies: receive,
            timeout: launch.timeout,
            generation,
            sequence: 0,
            _directory: directory,
        };
        let mut input = peer.child.stdin.take().ok_or(Fault::Disconnected)?;
        let mut output = peer.child.stdout.take().ok_or(Fault::Disconnected)?;
        thread::Builder::new()
            .name("mame-pipes".into())
            .spawn(move || {
                for (request, limit) in requests {
                    let reply = transfer(&mut input, &mut output, &request, limit);
                    // A refused read or save leaves the peer parked.
                    // The owner retires the child on terminal errors.
                    if replies.send(reply).is_err() {
                        break;
                    }
                }
            })?;
        Ok(peer)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn exchange(
        &mut self,
        op: u8,
        edge: u64,
        body: &[u8],
        limit: usize,
    ) -> Result<Vec<u8>, Fault> {
        self.sequence = self.sequence.checked_add(1).ok_or(Fault::Protocol)?;
        let mut request = Vec::with_capacity(wire::HEADER + body.len());
        request.extend(b"MS01");
        request.push(op);
        for n in [self.generation, self.sequence, edge] {
            request.extend(n.to_le_bytes());
        }
        request.extend(body);
        let gone = Fault::Disconnected;
        self.requests
            .as_ref()
            .ok_or(gone)?
            .send((request, limit))
            .map_err(|_| gone)?;
        let reply = self
            .replies
            .recv_timeout(self.timeout)
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => Fault::Timeout,
                mpsc::RecvTimeoutError::Disconnected => gone,
            })?;
        match reply {
            Err(Fault::Unavailable)
                if !matches!(op, wire::REGISTER | wire::RAM | wire::TAPE | wire::SAVE) =>
            {
                Err(Fault::Protocol)
            }
            other => other,
        }
    }

    pub fn retire(&mut self) {
        self.requests.take();
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        // Closing stdin lets the parked plugin schedule a clean exit.
        if self.requests.take().is_some() {
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(100) {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(2));
            }
        }
        self.retire();
    }
}

fn transfer(
    input: &mut impl Write,
    output: &mut impl Read,
    request: &[u8],
    limit: usize,
) -> Result<Vec<u8>, Fault> {
    let count = u32::try_from(request.len()).map_err(|_| Fault::Protocol)?;
    input.write_all(&count.to_le_bytes())?;
    input.write_all(request)?;
    input.flush()?;
    let mut length = [0; 4];
    output.read_exact(&mut length)?;
    let len = (u32::from_le_bytes(length) as usize)
        .checked_sub(wire::HEADER + 1)
        .filter(|&n| n <= limit)
        .ok_or(Fault::Protocol)?;
    let mut echo = [0; wire::HEADER + 1];
    output.read_exact(&mut echo)?;
    if echo[..wire::HEADER] != request[..wire::HEADER] {
        return Err(Fault::Protocol);
    }
    match echo[wire::HEADER] {
        0 => {
            let mut payload = vec![0; len];
            output.read_exact(&mut payload)?;
            Ok(payload)
        }
        1 if len == 0 => Err(Fault::Unavailable),
        _ => Err(Fault::Protocol),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FrameTransform, Speaker};

    fn sample_launch(media: BTreeMap<String, String>) -> Launch {
        let mono = Speaker {
            tag: ":mono".into(),
            channel: 0,
        };
        Launch {
            executable: PathBuf::from("/usr/bin/mame"),
            rom_path: PathBuf::from("/roms"),
            system: "c64".into(),
            media_digest: [0; 32],
            options_digest: [0; 32],
            law_digest: [0; 16],
            bindings: Vec::new(),
            speakers: [mono.clone(), mono],
            timeout: Duration::from_secs(5),
            media,
            slots: BTreeMap::new(),
            transform: FrameTransform::Raw,
        }
    }

    #[test]
    fn media_validation_accepts_standard_slots_and_safe_values() {
        let mut media = BTreeMap::new();
        media.insert("cart".into(), "/roms/ti99/frogger.rpk".into());
        media.insert("flop1".into(), "sys603.zip/system tools.img".into());
        media.insert("cass".into(), "frogger".into());
        media.insert("quik".into(), "c64_quik:frogger".into());
        media.insert("flop12".into(), "/roms/Frogger (1983).d64".into());
        assert_eq!(validate_media(&media), Ok(()));
    }

    #[test]
    fn media_validation_rejects_cli_flags_and_unsafe_slots() {
        for bad_slot in [
            "",
            "-cart",
            "--cart",
            "video",
            "sound",
            "autoboot_script",
            "plugins",
            "pluginspath",
            "rompath",
            "readconfig",
            "debug",
            "console",
            "bios",
            "cart0",
            "cart01",
            "cart100",
            "cart1a",
            "CART",
            "cart_1",
            "flop 1",
        ] {
            let mut media = BTreeMap::new();
            media.insert(bad_slot.into(), "frogger".into());
            assert_eq!(
                validate_media(&media),
                Err(Fault::Configuration),
                "{bad_slot}"
            );
        }
    }

    #[test]
    fn media_validation_rejects_flag_injection_control_chars_and_traversal() {
        for bad_value in [
            "",
            "   ",
            " frogger",
            "frogger ",
            "-video",
            "--help",
            ".",
            "..",
            "./frogger.d64",
            "../frogger.d64",
            "/roms/../etc/passwd",
            "a/../b",
            "a\\b.d64",
            "frogger\0.d64",
            "frogger\n-video",
            "frogger\r",
            &"x".repeat(MAX_MEDIA_VALUE_LEN + 1),
        ] {
            let mut media = BTreeMap::new();
            media.insert("cart".into(), bad_value.into());
            assert_eq!(
                validate_media(&media),
                Err(Fault::Configuration),
                "{bad_value:?}"
            );
        }
        let mut too_many = BTreeMap::new();
        for i in 1..=17 {
            too_many.insert(format!("flop{i}"), format!("disk{i}.d64"));
        }
        assert_eq!(validate_media(&too_many), Err(Fault::Configuration));
    }

    #[test]
    fn device_slots_preserve_defaults_and_sort_after_media() {
        let mut launch = sample_launch(BTreeMap::new());
        let roms = Path::new("/roms");
        let expected = |pairs: &[&str]| {
            ["c64", "-rompath", "/roms"]
                .iter()
                .chain(pairs)
                .chain(FIXED_FLAGS)
                .map(OsString::from)
                .collect::<Vec<_>>()
        };
        assert_eq!(command_args(&launch, roms).unwrap(), expected(&[]));

        launch.media.insert("cart".into(), "example".into());
        launch.slots.insert("joy2".into(), "paddles".into());
        launch.slots.insert("joy1".into(), "joy".into());
        launch.slots.insert("exp:sub_1".into(), "dev_2".into());
        let pairs = [
            "-cart",
            "example",
            "-exp:sub_1",
            "dev_2",
            "-joy1",
            "joy",
            "-joy2",
            "paddles",
        ];
        assert_eq!(command_args(&launch, roms).unwrap(), expected(&pairs));
    }

    #[test]
    fn device_slots_reject_global_flags_aliases_and_media_before_launch() {
        let mut launch = sample_launch(BTreeMap::from([("cart".into(), "example".into())]));
        for key in [
            "rompath",
            "autoboot_script",
            "sound",
            "video",
            "window",
            "skip_gameinfo",
            "nothrottle",
            "bench",
            "state",
            "plugin",
            "plugins",
            "pluginspath",
            "debug",
            "joy",
            "rp",
            "cart",
            "cartridge",
            "flop1",
            "video:joy1",
            "unknown",
        ] {
            launch.slots =
                BTreeMap::from([("joy1".into(), "joy".into()), (key.into(), "x".into())]);
            assert_eq!(launch.mapping_bytes(), Err(Fault::Configuration), "{key}");
            assert_eq!(
                command_args(&launch, Path::new("/roms")),
                Err(Fault::Configuration),
                "{key}"
            );
        }
    }

    #[test]
    fn device_slots_require_bounded_ascii_identifiers() {
        let media = BTreeMap::new();
        for bad in [
            "",
            "-joy1",
            "--joy1",
            "joy 1",
            "joy1 ",
            "joy1\n",
            "joy1\0",
            "joy\t1",
            "joy/1",
            "joy\\1",
            "JOY1",
            "jöy1",
            "joy.1",
            "joy,1",
            "joy=1",
            &"x".repeat(256),
        ] {
            for (slot, device) in [(bad, "joy"), ("joy1", bad)] {
                let slots = BTreeMap::from([(slot.into(), device.into())]);
                assert_eq!(
                    validate_slots(&slots, &media),
                    Err(Fault::Configuration),
                    "{bad:?}"
                );
            }
        }
        for key in [
            ":joy1", "joy1:", "exp::joy", "joy0", "joy01", "exp:-x", "exp:a/b",
        ] {
            let slots = BTreeMap::from([(key.into(), "joy".into())]);
            assert_eq!(validate_slots(&slots, &media), Err(Fault::Configuration));
        }
        let slots = (1..=17)
            .map(|i| (format!("slot{i}"), "dev".into()))
            .collect();
        assert_eq!(validate_slots(&slots, &media), Err(Fault::Configuration));
    }

    #[test]
    fn command_args_places_media_deterministically_before_fixed_flags() {
        let mut media = BTreeMap::new();
        media.insert("flop1".into(), "/roms/frogger.d64".into());
        media.insert("cart".into(), "frogger".into());
        let launch = sample_launch(media);
        let args = command_args(&launch, Path::new("/roms")).unwrap();
        let strings: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            &strings[..7],
            &[
                "c64",
                "-rompath",
                "/roms",
                "-cart",
                "frogger",
                "-flop1",
                "/roms/frogger.d64",
            ]
        );
        assert_eq!(strings[7], "-noreadconfig");
        assert!(strings.ends_with(&["-lightgunprovider".into(), "none".into()]));
    }
}
