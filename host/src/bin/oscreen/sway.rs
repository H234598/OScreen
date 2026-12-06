use std::{path::PathBuf, time::Duration};

use anyhow::{bail, ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    time::timeout,
};

use super::Output;

const MAGIC: &[u8; 6] = b"i3-ipc";
const COMMAND: u32 = 0;
const SUBSCRIBE: u32 = 2;
const GET_OUTPUTS: u32 = 3;
const OUTPUT_EVENT: u32 = 0x8000_0001;
const SHUTDOWN_EVENT: u32 = 0x8000_0006;
const IO_TIMEOUT: Duration = Duration::from_secs(3);

pub struct Sway(pub PathBuf);

#[derive(Deserialize)]
struct Reply {
    success: bool,
    error: Option<String>,
}

impl Reply {
    fn check(&self) -> Result<()> {
        ensure!(self.success, "Sway: {}", self.error.as_deref().unwrap_or("request failed"));
        Ok(())
    }
}

async fn send(stream: &mut UnixStream, kind: u32, payload: &str) -> Result<()> {
    let mut header = [0; 14];
    header[..6].copy_from_slice(MAGIC);
    header[6..10].copy_from_slice(&u32::try_from(payload.len())?.to_ne_bytes());
    header[10..].copy_from_slice(&kind.to_ne_bytes());
    stream.write_all(&header).await?;
    stream.write_all(payload.as_bytes()).await?;
    Ok(())
}

async fn receive(stream: &mut UnixStream) -> Result<(u32, Vec<u8>)> {
    let mut header = [0; 14];
    stream.read_exact(&mut header).await?;
    ensure!(&header[..6] == MAGIC, "Invalid Sway IPC header");
    let len = u32::from_ne_bytes(header[6..10].try_into()?) as usize;
    let kind = u32::from_ne_bytes(header[10..].try_into()?);
    ensure!(len <= 1024 * 1024, "Oversized Sway IPC response");
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).await?;
    Ok((kind, bytes))
}

impl Sway {
    async fn exchange<T: DeserializeOwned>(
        &self,
        kind: u32,
        payload: &str,
    ) -> Result<(UnixStream, T)> {
        timeout(IO_TIMEOUT, async {
            let mut socket = UnixStream::connect(&self.0)
                .await
                .context("Connect to Sway IPC")?;
            send(&mut socket, kind, payload).await?;
            let (response_type, bytes) = receive(&mut socket).await?;
            ensure!(response_type == kind, "Unexpected Sway IPC response type");
            Ok((socket, serde_json::from_slice(&bytes)?))
        })
        .await
        .context("Sway IPC request timed out")?
    }

    pub async fn outputs(&self) -> Result<Vec<Output>> {
        Ok(self.exchange(GET_OUTPUTS, "").await?.1)
    }

    pub async fn command(&self, command: &str) -> Result<()> {
        let (_, replies): (_, Vec<Reply>) = self.exchange(COMMAND, command).await?;
        ensure!(!replies.is_empty(), "Missing Sway command result");
        for reply in replies {
            reply.check()?;
        }
        Ok(())
    }

    pub async fn events(&self) -> Result<UnixStream> {
        let (socket, reply): (_, Reply) = self.exchange(SUBSCRIBE, r#"["output","shutdown"]"#).await?;
        reply.check()?;
        Ok(socket)
    }
}

pub async fn next_output(socket: &mut UnixStream) -> Result<bool> {
    match receive(socket).await?.0 {
        OUTPUT_EVENT => Ok(true),
        SHUTDOWN_EVENT => Ok(false),
        _ => bail!("Unexpected event on Sway output subscription"),
    }
}
