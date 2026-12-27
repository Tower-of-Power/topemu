// SPDX-License-Identifier: MPL-2.0
//! The session thread retains the process handle. Only the worker touches
//! the pipes, so the same deadline covers a full pipe and a silent child.

use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

use crate::{Fault, Launch, wire};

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
        fs::write(directory.0.join("boot.lua"), include_bytes!("boot.lua"))?;
        let roms = launch.rom_path.canonicalize()?;
        if !roms.is_dir() || roms.to_string_lossy().contains([';', '$']) {
            return Err(Fault::Configuration);
        }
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
            .arg(&launch.system)
            .arg("-rompath")
            .arg(roms)
            .args([
                "-noreadconfig",
                "-noautosave",
                "-skip_gameinfo",
                "-nothrottle",
                "-noautoframeskip",
                "-frameskip",
                "0",
                "-video",
                "none",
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
            ])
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
            Err(Fault::Unavailable) if !matches!(op, wire::REGISTER | wire::RAM | wire::SAVE) => {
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
