// SPDX-License-Identifier: MPL-2.0
//! The owner can always retire the child, even while the worker is blocked
//! writing a large state. No second request can race a late reply.

use std::{
    ffi::OsString,
    io::{self, Read, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{Fault, Launch};

const MAX_JSON: usize = 4 << 20;
pub(super) const MAX_BINARY: usize = 64 << 20;
const GRACE: Duration = Duration::from_millis(250);
const TAIL: usize = 8192;

pub(super) struct Reply {
    pub header: Value,
    pub binary: Vec<u8>,
}

impl Reply {
    pub fn header_only(self) -> Result<Value, Fault> {
        if self.binary.is_empty() {
            Ok(self.header)
        } else {
            Err(Fault::Protocol)
        }
    }
}

struct Request {
    json: Vec<u8>,
    binary: Vec<u8>,
}

fn lengths(json: usize, binary: usize) -> bool {
    (1..=MAX_JSON).contains(&json) && binary <= MAX_BINARY
}

fn transfer(input: &mut impl Write, output: &mut impl Read, req: &Request) -> Result<Reply, Fault> {
    let count = |n| {
        u32::try_from(n)
            .map(u32::to_le_bytes)
            .map_err(|_| Fault::Configuration)
    };
    input.write_all(b"TPB1")?;
    input.write_all(&count(req.json.len())?)?;
    input.write_all(&count(req.binary.len())?)?;
    input.write_all(&req.json)?;
    input.write_all(&req.binary)?;
    input.flush()?;

    let mut word = [0; 4];
    output.read_exact(&mut word)?;
    if word != *b"TPB1" {
        return Err(Fault::Protocol);
    }
    output.read_exact(&mut word)?;
    let json = u32::from_le_bytes(word) as usize;
    output.read_exact(&mut word)?;
    let size = u32::from_le_bytes(word) as usize;
    if !lengths(json, size) {
        return Err(Fault::Protocol);
    }
    let mut bytes = vec![0; json];
    output.read_exact(&mut bytes)?;
    let header: Value = serde_json::from_slice(&bytes).map_err(|_| Fault::Protocol)?;
    match header.get("ok").and_then(Value::as_bool) {
        Some(true) => {
            let mut binary = vec![0; size];
            output.read_exact(&mut binary)?;
            Ok(Reply { header, binary })
        }
        Some(false) if size == 0 => {
            let message = header["error"].as_str().ok_or(Fault::Protocol)?;
            Err(Fault::Refused(message.to_owned()))
        }
        _ => Err(Fault::Protocol),
    }
}

fn drain(mut pipe: impl Read, tail: &Mutex<Vec<u8>>) {
    let mut buffer = [0; 4096];
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                let mut log = tail
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let discard = (log.len() + n).saturating_sub(TAIL);
                log.drain(..discard);
                log.extend_from_slice(&buffer[..n]);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
}

pub(super) struct Peer {
    child: Option<Child>,
    program: OsString,
    send: Option<mpsc::Sender<Request>>,
    receive: mpsc::Receiver<Result<Reply, Fault>>,
    timeout: Duration,
    tail: Arc<Mutex<Vec<u8>>>,
    drained: mpsc::Receiver<()>,
    pub fault: Option<Fault>,
}

impl Peer {
    pub fn spawn(config: &Launch) -> Result<Self, Fault> {
        if !(Duration::from_millis(1)..=Duration::from_secs(600)).contains(&config.timeout)
            || config
                .env
                .iter()
                .any(|(key, _)| key.is_empty() || key.contains(['=', '\0']))
        {
            return Err(Fault::Configuration);
        }
        let mut cmd = Command::new(std::path::absolute(&config.executable)?);
        if let Some(args) = &config.args {
            cmd.args(args);
        } else {
            cmd.arg("--topemu-bridge");
        }
        if let Some(cwd) = &config.cwd {
            cmd.current_dir(cwd);
        }
        let mut child = cmd
            .envs(config.env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (send, requests) = mpsc::channel();
        let (replies, receive) = mpsc::channel();
        let (done, drained) = mpsc::channel();
        let tail = Arc::new(Mutex::new(Vec::new()));
        // From here on even failed worker creation goes through Drop.
        let peer = Self {
            child: Some(child),
            program: cmd.get_program().to_owned(),
            send: Some(send),
            receive,
            timeout: config.timeout,
            tail: Arc::clone(&tail),
            drained,
            fault: None,
        };
        let mut input = stdin.ok_or(Fault::Disconnected)?;
        let mut output = io::BufReader::new(stdout.ok_or(Fault::Disconnected)?);
        let diagnostics = stderr.ok_or(Fault::Disconnected)?;
        thread::Builder::new()
            .name("tpb-stderr".into())
            .spawn(move || {
                drain(diagnostics, &tail);
                let _ = done.send(());
            })?;
        thread::Builder::new()
            .name("tpb-pipes".into())
            .spawn(move || {
                for request in requests {
                    let result = transfer(&mut input, &mut output, &request);
                    if replies.send(result).is_err() {
                        break;
                    }
                }
            })?;
        Ok(peer)
    }

    pub fn stderr(&self) -> Vec<u8> {
        self.tail
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn exchange(&self, request: Request, timeout: Duration) -> Result<Reply, Fault> {
        self.send
            .as_ref()
            .ok_or(Fault::Disconnected)?
            .send(request)
            .map_err(|_| Fault::Disconnected)?;
        self.receive
            .recv_timeout(timeout)
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Disconnected => Fault::Disconnected,
                mpsc::RecvTimeoutError::Timeout => Fault::Timeout,
            })?
    }

    pub fn call<T>(
        &mut self,
        header: &Value,
        binary: Vec<u8>,
        decode: impl FnOnce(Reply) -> Result<T, Fault>,
    ) -> Result<T, Fault> {
        if let Some(fault) = &self.fault {
            return Err(fault.clone());
        }
        let json = serde_json::to_vec(header).map_err(|_| Fault::Configuration)?;
        if !lengths(json.len(), binary.len()) {
            return Err(Fault::Configuration);
        }
        let result = self
            .exchange(Request { json, binary }, self.timeout)
            .and_then(decode);
        if matches!(result, Err(Fault::Refused(_))) {
            return result;
        }
        result.inspect_err(|fault| {
            self.fault = Some(fault.clone());
            self.reap();
            let _ = self.drained.recv_timeout(GRACE);
        })
    }

    fn reap(&mut self) {
        self.send.take();
        if let Some(mut child) = self.child.take() {
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = writeln!(
                    io::stderr(),
                    "Stopping TPB1 PID {} ({:?}, parent {})",
                    child.id(),
                    self.program,
                    std::process::id()
                );
                let _ = child.kill();
            }
            let _ = child.wait();
        }
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        if self.child.is_none() {
            return;
        }
        let start = Instant::now();
        let shutdown = Request {
            json: br#"{"cmd":"shutdown"}"#.to_vec(),
            binary: Vec::new(),
        };
        if self
            .exchange(shutdown, self.timeout.min(GRACE))
            .and_then(Reply::header_only)
            .is_ok()
        {
            while start.elapsed() < GRACE {
                if !matches!(self.child.as_mut().map(Child::try_wait), Some(Ok(None))) {
                    break;
                }
                thread::sleep(Duration::from_millis(2));
            }
        }
        self.reap();
    }
}

#[test]
fn exact_framing_rejects_truncation_and_invalid_prefixes() {
    let request = Request {
        json: br#"{"cmd":"load_state"}"#.to_vec(),
        binary: vec![0, 255],
    };
    let ack = b"TPB1\x0b\0\0\0\0\0\0\0{\"ok\":true}";
    let mut sent = Vec::new();
    let reply = transfer(&mut sent, &mut &ack[..], &request).unwrap();
    assert!(reply.binary.is_empty());
    assert_eq!(
        sent,
        b"TPB1\x14\0\0\0\x02\0\0\0{\"cmd\":\"load_state\"}\0\xff"
    );
    for end in 0..ack.len() {
        assert!(transfer(&mut io::sink(), &mut &ack[..end], &request).is_err());
    }
    for index in [0, 7, 11, 12] {
        let mut bad = *ack;
        bad[index] = 255;
        assert!(matches!(
            transfer(&mut io::sink(), &mut &bad[..], &request),
            Err(Fault::Protocol)
        ));
    }
    assert!(lengths(MAX_JSON, MAX_BINARY));
    assert!(!lengths(0, 0));
    assert!(!lengths(MAX_JSON + 1, 0));
    assert!(!lengths(1, MAX_BINARY + 1));
}
