// SPDX-License-Identifier: MPL-2.0
//! One outstanding TPB1 request. The deadline covers both pipes, including
//! a large `load_state` sent to a child that has stopped reading.

use std::{
    io::{self, Read, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{Result, ToolError};

const MAX_JSON: usize = 4 << 20;
pub(super) const MAX_BINARY: usize = 64 << 20;
const STDERR_LIMIT: usize = 8192;
const GRACE: Duration = Duration::from_millis(250);

pub(crate) struct Frame {
    pub header: Value,
    pub binary: Vec<u8>,
}

fn lengths(json: usize, binary: usize) -> io::Result<(u32, u32)> {
    if !(1..=MAX_JSON).contains(&json) || binary > MAX_BINARY {
        return Err(io::Error::other(format!(
            "invalid TPB1 lengths ({json}, {binary})"
        )));
    }
    Ok((u32::try_from(json).unwrap(), u32::try_from(binary).unwrap()))
}

pub(crate) fn write_frame(mut output: impl Write, header: &[u8], binary: &[u8]) -> io::Result<()> {
    let (j, b) = lengths(header.len(), binary.len())?;
    output.write_all(b"TPB1")?;
    output.write_all(&j.to_le_bytes())?;
    output.write_all(&b.to_le_bytes())?;
    output.write_all(header)?;
    output.write_all(binary)?;
    output.flush()
}

pub(crate) fn read_frame(mut input: impl Read) -> io::Result<Frame> {
    let mut prefix = [0; 12];
    input.read_exact(&mut prefix)?;
    if &prefix[..4] != b"TPB1" {
        return Err(io::Error::other(
            "bad TPB1 magic (stdout is reserved for the bridge)",
        ));
    }
    let j = u32::from_le_bytes(prefix[4..8].try_into().unwrap()) as usize;
    let b = u32::from_le_bytes(prefix[8..].try_into().unwrap()) as usize;
    lengths(j, b)?;
    let mut bytes = vec![0; j];
    input.read_exact(&mut bytes)?;
    let header: Value = serde_json::from_slice(&bytes)?;
    if !header.is_object() {
        return Err(io::Error::other("expected a TPB1 JSON object"));
    }
    let mut binary = vec![0; b];
    input.read_exact(&mut binary)?;
    Ok(Frame { header, binary })
}

fn drain(mut stderr: impl Read, tail: &Mutex<Vec<u8>>) {
    let mut buf = [0; 4096];
    loop {
        match stderr.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let mut tail = tail.lock().unwrap();
                let discard = (tail.len() + n).saturating_sub(STDERR_LIMIT);
                tail.drain(..discard);
                tail.extend_from_slice(&buf[..n]);
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
}

type Request = (Vec<u8>, Vec<u8>);

pub(super) struct Transport {
    child: Option<Child>,
    program: std::ffi::OsString,
    requests: mpsc::Sender<Request>,
    replies: mpsc::Receiver<io::Result<Frame>>,
    timeout: Duration,
    tail: Arc<Mutex<Vec<u8>>>,
    drained: mpsc::Receiver<()>,
}

impl Transport {
    pub fn spawn(cmd: &mut Command, timeout: Duration) -> Result<Self> {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| ToolError(format!("Could not start native port: {e}")))?;
        let mut input = child.stdin.take().unwrap();
        let mut output = io::BufReader::new(child.stdout.take().unwrap());
        let stderr = child.stderr.take().unwrap();
        let (requests, rx) = mpsc::channel::<Request>();
        let (tx, replies) = mpsc::channel();
        let (done, drained) = mpsc::channel();
        let tail = Arc::new(Mutex::new(Vec::new()));
        // Own the child before any fallible thread creation.
        let transport = Self {
            child: Some(child),
            program: cmd.get_program().to_owned(),
            requests,
            replies,
            timeout,
            tail: tail.clone(),
            drained,
        };
        let failed = |e| ToolError(format!("Could not start native I/O worker: {e}"));
        thread::Builder::new()
            .name("tpb-stderr".into())
            .spawn(move || {
                drain(stderr, &tail);
                let _ = done.send(());
            })
            .map_err(failed)?;
        #[cfg(test)]
        let libtest = cmd.get_program() == std::env::current_exe().unwrap();
        thread::Builder::new()
            .name("tpb-rpc".into())
            .spawn(move || {
                #[cfg(test)]
                if libtest {
                    crate::tests::native::skip_test_banner(&mut output);
                }
                while let Ok((header, binary)) = rx.recv() {
                    let reply = write_frame(&mut input, &header, &binary)
                        .and_then(|()| read_frame(&mut output));
                    if tx.send(reply).is_err() {
                        break;
                    }
                }
            })
            .map_err(failed)?;
        Ok(transport)
    }

    fn exchange(&self, header: Vec<u8>, binary: Vec<u8>, timeout: Duration) -> Result<Frame> {
        self.requests
            .send((header, binary))
            .map_err(|_| ToolError::new("RPC worker stopped"))?;
        self.replies
            .recv_timeout(timeout)
            .map_err(|e| match e {
                mpsc::RecvTimeoutError::Timeout => {
                    ToolError(format!("timed out after {} ms", timeout.as_millis()))
                }
                mpsc::RecvTimeoutError::Disconnected => ToolError::new("RPC worker stopped"),
            })?
            .map_err(|e| ToolError(format!("TPB1 I/O: {e}")))
    }

    /// A valid refusal leaves the port ready. Any other error may have lost
    /// synchronization, including malformed metadata after a successful step.
    pub fn call<T>(
        &mut self,
        request: &Value,
        bytes: Vec<u8>,
        decode: impl FnOnce(Frame) -> Result<T>,
    ) -> Result<T> {
        let command = super::text(request, "cmd")?;
        if self.child.is_none() {
            return Err(ToolError::new(
                "Native port disconnected. Reopen the session.",
            ));
        }
        let header = request.to_string().into_bytes();
        lengths(header.len(), bytes.len()).map_err(|e| ToolError(e.to_string()))?;
        let result = match self.exchange(header, bytes, self.timeout) {
            Ok(frame) if frame.header["ok"] == true => decode(frame),
            Ok(frame) => {
                if frame.header["ok"] == false
                    && frame.binary.is_empty()
                    && let Some(message) = frame.header["error"].as_str()
                {
                    return Err(ToolError(format!("Native {command}: {message}")));
                }
                Err(ToolError::new(
                    "invalid TPB1 reply (expected ok or an error)",
                ))
            }
            Err(e) => Err(e),
        };
        result.map_err(|e| {
            self.reap();
            // Descendants may have inherited a pipe. Never join indefinitely.
            let _ = self.drained.recv_timeout(GRACE);
            let tail = self.tail.lock().unwrap();
            let log = String::from_utf8_lossy(&tail);
            ToolError(format!(
                "Native {command}: {e}{}{}",
                if log.is_empty() { "" } else { "\nstderr: " },
                log.trim_end()
            ))
        })
    }

    fn reap(&mut self) {
        if let Some(mut child) = self.child.take() {
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = writeln!(
                    io::stderr(),
                    "Stopping native port PID {} ({:?}, parent {})",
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

impl Drop for Transport {
    fn drop(&mut self) {
        if self.child.is_none() {
            return;
        }
        let deadline = Instant::now() + GRACE;
        let msg = json!({"cmd":"shutdown"}).to_string().into_bytes();
        if self.exchange(msg, vec![], GRACE.min(self.timeout)).is_ok() {
            while Instant::now() < deadline {
                if !matches!(self.child.as_mut().unwrap().try_wait(), Ok(None)) {
                    break;
                }
                thread::sleep(Duration::from_millis(2));
            }
        }
        self.reap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framing_checks_magic_lengths_json_and_every_truncation() {
        let mut wire = vec![];
        write_frame(&mut wire, b"{}", &[0, 0xff]).unwrap();
        assert_eq!(wire, b"TPB1\x02\0\0\0\x02\0\0\0{}\0\xff");
        for end in 0..wire.len() {
            assert!(read_frame(&wire[..end]).is_err());
        }
        assert_eq!(read_frame(&wire[..]).unwrap().binary, [0, 0xff]);
        for index in [0, 7, 11, 12] {
            let mut bad = wire.clone();
            bad[index] = 0xff;
            assert!(read_frame(&bad[..]).is_err());
        }
        assert!(lengths(MAX_JSON, MAX_BINARY).is_ok());
        assert!(lengths(MAX_JSON + 1, 0).is_err());
        assert!(lengths(1, MAX_BINARY + 1).is_err());
        assert!(lengths(0, 0).is_err());
    }
}
