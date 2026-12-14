use std::{io, process::Stdio as Redirect, time::Duration};

use serde::{Serialize, de::DeserializeOwned};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, ChildStdout, Command},
    task::JoinHandle,
    time,
};

use super::{NATIVE_INPUT_FRAME_BYTES, StopEvidence, process::Tree};

pub(super) const WRITE: Duration = Duration::from_secs(10);
const DRAIN: Duration = Duration::from_secs(5);
const MAX_EVENT: usize = 4 * 1024 * 1024;

pub(super) fn encode(value: &impl Serialize, cap: usize) -> io::Result<Vec<u8>> {
    // Bound allocation during serialization, including the trailing newline.
    struct Bounded(Vec<u8>, usize);
    impl io::Write for Bounded {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() >= self.1.saturating_sub(self.0.len()) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut bytes = Bounded(Vec::new(), cap);
    serde_json::to_writer(&mut bytes, value).map_err(|_| io::ErrorKind::InvalidData)?;
    bytes.0.push(b'\n');
    Ok(bytes.0)
}

// `fill_buf` is cancellation-safe; keep consumed bytes across select branches.
// EOF with a partial frame is not clean EOF, even if the bytes parse as JSON.
pub(super) async fn line<R: AsyncBufRead + Unpin, T: DeserializeOwned>(
    reader: &mut R,
    pending: &mut Vec<u8>,
    cap: usize,
) -> io::Result<Option<T>> {
    loop {
        let chunk = reader.fill_buf().await?;
        if chunk.is_empty() {
            return if pending.is_empty() {
                Ok(None)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
        let end = chunk.iter().position(|&b| b == b'\n');
        let n = end.map_or(chunk.len(), |end| end + 1);
        if n > cap.saturating_sub(pending.len()) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        pending.extend_from_slice(&chunk[..n]);
        reader.consume(n);
        if end.is_some() {
            let item = serde_json::from_slice(pending).map_err(|_| io::ErrorKind::InvalidData);
            pending.clear();
            return Ok(Some(item?));
        }
    }
}

pub(super) struct Stdio {
    tree: Tree,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    stderr: JoinHandle<io::Result<u64>>,
    pending: Vec<u8>,
}

impl Stdio {
    pub(super) fn spawn(mut command: Command) -> io::Result<Self> {
        command
            .stdin(Redirect::piped())
            .stdout(Redirect::piped())
            .stderr(Redirect::piped());
        let mut tree = Tree::spawn(command)?;
        let (stdin, stdout, mut stderr) = tree.pipes();
        let stderr =
            tokio::spawn(async move { tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await });
        Ok(Self {
            tree,
            stdin,
            stdout: BufReader::new(stdout),
            stderr,
            pending: Vec::new(),
        })
    }

    pub(super) async fn send(&mut self, value: &impl Serialize) -> io::Result<()> {
        let bytes = encode(value, NATIVE_INPUT_FRAME_BYTES)?;
        time::timeout(WRITE, self.stdin.write_all(&bytes)).await?
    }

    pub(super) async fn next<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        line(&mut self.stdout, &mut self.pending, MAX_EVENT).await
    }

    pub(super) async fn read_document(&mut self) -> io::Result<serde_json::Value> {
        let mut bytes = Vec::new();
        (&mut self.stdout)
            .take((MAX_EVENT + 1) as u64)
            .read_to_end(&mut bytes)
            .await?;
        if bytes.len() > MAX_EVENT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        serde_json::from_slice(&bytes).map_err(|_| io::ErrorKind::InvalidData.into())
    }

    pub(super) async fn document(
        command: Command,
    ) -> io::Result<(serde_json::Value, StopEvidence)> {
        let mut io = Self::spawn(command)?;
        let document = io.read_document().await;
        let stop = io.finish().await;
        Ok((document?, stop))
    }

    pub(super) async fn finish(self) -> StopEvidence {
        let Self {
            mut tree,
            stdin,
            mut stdout,
            mut stderr,
            ..
        } = self;
        drop(stdin);
        let (stopped, drained) = tokio::join!(
            tree.finish(false),
            time::timeout(DRAIN, async {
                let (out, err) = tokio::join!(
                    async { tokio::io::copy(&mut stdout, &mut tokio::io::sink()).await },
                    &mut stderr,
                );
                out.is_ok() && matches!(err, Ok(Ok(_)))
            })
        );
        if drained.is_err() {
            stderr.abort();
        }
        if stopped && drained == Ok(true) {
            StopEvidence::Quiescent
        } else {
            StopEvidence::Unknown
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{encode, line};

    #[test]
    fn native_input_frame_fits_a_double_escaped_turn() {
        let payload = "\\".repeat((super::super::NATIVE_TURN_BYTES - 2) / 2);
        let turn = serde_json::to_string(&payload).unwrap();
        assert_eq!(turn.len(), super::super::NATIVE_TURN_BYTES);
        let frame = json!({"id": 1, "params": {"text": turn}});
        assert!(
            encode(&frame, super::NATIVE_INPUT_FRAME_BYTES)
                .unwrap()
                .len()
                > 1024 * 1024
        );
    }

    #[tokio::test]
    async fn framing_distinguishes_truncation_oversize_invalid_and_clean_eof() {
        for (bytes, cap, kind) in [
            (&b"{}"[..], 3, std::io::ErrorKind::UnexpectedEof),
            (&b"{}\n"[..], 2, std::io::ErrorKind::InvalidData),
            (&b"{\n"[..], 3, std::io::ErrorKind::InvalidData),
        ] {
            assert_eq!(
                line::<_, Value>(&mut &*bytes, &mut Vec::new(), cap)
                    .await
                    .unwrap_err()
                    .kind(),
                kind
            );
        }
        let mut input = &b"{}\n"[..];
        let mut pending = Vec::new();
        assert_eq!(
            line::<_, Value>(&mut input, &mut pending, 3).await.unwrap(),
            Some(json!({}))
        );
        assert_eq!(
            line::<_, Value>(&mut input, &mut pending, 3).await.unwrap(),
            None
        );
        assert_eq!(encode(&json!({}), 3).unwrap(), b"{}\n");
        assert!(encode(&json!({}), 2).is_err());
    }
}
