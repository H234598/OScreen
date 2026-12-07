use std::{
    future,
    io::{self, Write},
    pin::Pin,
    process::{ExitStatus, Stdio},
    sync::Arc,
    task::{Context as TaskContext, Poll},
    thread,
};

use anyhow::{Context, Result};
use tokio::{
    io::{AsyncReadExt, AsyncWrite},
    process::{Child, ChildStdout, Command},
    sync::{broadcast, oneshot},
};
use uscreen::{avi::AviDemuxer, video_feed::{Event, VideoFeed}};

use super::{Extent, Output};

const FILTER: &str = concat!(
    "scale=1920:1080:force_original_aspect_ratio=decrease:force_divisible_by=2,",
    "pad=1920:1080:(ow-iw)/2:(oh-ih)/2,setsar=1"
);
// libav writes the AVI pipe to FD 3. Keep all recorder diagnostics on stderr.
const LAUNCH: &str = r#"exec 3>&1 1>&2; exec wf-recorder "$@""#;

#[derive(Debug, PartialEq, Eq)]
pub struct Source {
    name: String,
    size: Extent,
}

impl Source {
    pub fn from_output(source: Option<&Output>) -> Option<Self> {
        let output = source.filter(|output| output.active)?;
        let size = output.current_mode.clone()?;
        (size.width > 0 && size.height > 0).then(|| Self { name: output.name.clone(), size })
    }

    fn recorder_args(&self) -> [&str; 19] {
        [
            "--output", &self.name,
            "--file", "pipe:3",
            "--muxer", "avi",
            "--codec", "libx264",
            "--pixel-format", "yuv420p",
            "--filter", FILTER,
            "--codec-param", "preset=veryfast",
            "--codec-param", "tune=zerolatency",
            // Older libav/wf-recorder combinations pass a 1 us timebase to
            // x264 without a frame-rate hint. Set the hint without making CFR.
            "--codec-param", "x264-params=repeat-headers=1:annexb=1:keyint=60:fps=60/1",
            "--overwrite",
        ]
    }
}

pub struct Recording {
    pub source: Source,
    pub generation: u64,
    child: Child,
    stdout: ChildStdout,
    demux: AviDemuxer,
    buffer: Vec<u8>,
}

impl Recording {
    pub fn start(source: Source, generation: u64) -> Result<Self> {
        let mut child = Command::new("/bin/sh")
            .args(["-c", LAUNCH, "oscreen-capture"])
            .args(source.recorder_args())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .context("Start wf-recorder for OScreen")?;
        let stdout = child.stdout.take().context("Open OScreen recorder pipe")?;
        Ok(Self {
            source, generation, child, stdout,
            demux: AviDemuxer::default(),
            buffer: vec![0; 64 * 1024],
        })
    }

    pub async fn stop(mut self) -> Result<()> {
        // Reap the old writer before a new encoder may write to the same FD.
        self.child.kill().await.context("Stop previous OScreen encoder")
    }
}

pub enum Read {
    Frames(u64, Vec<Vec<u8>>),
    Exited(ExitStatus),
}

pub async fn read(recording: &mut Option<Recording>) -> Result<Read> {
    let Some(recording) = recording else { return future::pending().await };
    let n = recording.stdout.read(&mut recording.buffer).await?;
    if n == 0 {
        return Ok(Read::Exited(recording.child.wait().await?));
    }
    let frames = recording.demux.push(&recording.buffer[..n])?;
    Ok(Read::Frames(recording.generation, frames))
}

pub fn stdout_consumer(feed: &Arc<VideoFeed>) -> oneshot::Receiver<io::Result<()>> {
    let mut subscription = feed.subscribe();
    let feed = Arc::downgrade(feed);
    let (done, status) = oneshot::channel();
    // A blocked reader of stdout must not block source switching or other consumers.
    thread::spawn(move || {
        let mut write_video = || -> io::Result<()> {
            let mut out = io::stdout().lock();
            'rejoin: loop {
                let mut ready = !subscription.bootstrap.is_empty();
                for frame in subscription.bootstrap.drain(..) {
                    out.write_all(&frame.data)?;
                }
                out.flush()?;
                loop {
                    match subscription.live.blocking_recv() {
                        Ok(Event::Reset(_)) => ready = false,
                        Ok(Event::Frame(frame)) => {
                            ready |= frame.keyframe;
                            if ready {
                                out.write_all(&frame.data)?;
                                out.flush()?;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let Some(feed) = feed.upgrade() else { return Ok(()) };
                            subscription = feed.subscribe();
                            continue 'rejoin;
                        }
                        Err(broadcast::error::RecvError::Closed) => return Ok(()),
                    }
                }
            }
        };
        let _ = done.send(write_video());
    });
    status
}

// Used only on the detached stdout thread, so waiting for a pipe reader never
// runs a blocking write on the controller's async runtime.
struct BlockingWriter<W>(W);

impl<W: Write + Unpin> AsyncWrite for BlockingWriter<W> {
    fn poll_write(mut self: Pin<&mut Self>, _: &mut TaskContext<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(self.0.write(bytes))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _: &mut TaskContext<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(self.0.flush())
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(cx)
    }
}

pub fn android_stdout_consumer(feed: &Arc<VideoFeed>) -> oneshot::Receiver<io::Result<()>> {
    let runtime = tokio::runtime::Handle::current();
    let feed = Arc::clone(feed);
    let (done, status) = oneshot::channel();
    thread::spawn(move || {
        let mut out = BlockingWriter(io::stdout().lock());
        let _ = done.send(runtime.block_on(feed.write_android(&mut out)));
    });
    status
}

pub async fn stdout_closed(status: &mut Option<oneshot::Receiver<io::Result<()>>>) -> Result<()> {
    match status {
        Some(status) => Ok(status.await??),
        None => future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(name: &str, width: u32) -> Output {
        Output {
            name: name.into(),
            active: true,
            current_mode: Some(Extent { width, height: 768 }),
            scale: Some(1.0),
            rect: None,
        }
    }

    #[test]
    fn restarts_for_source_or_pixel_extent_changes_not_scale() {
        let a = output("Virtual-1", 1024);
        assert_ne!(Source::from_output(Some(&a)), Source::from_output(Some(&output("HEADLESS-1", 1024))));
        assert_ne!(Source::from_output(Some(&a)), Source::from_output(Some(&output("Virtual-1", 1280))));
        let b = Output { scale: Some(1.5), ..a.clone() };
        assert_eq!(Source::from_output(Some(&a)), Source::from_output(Some(&b)));
        assert_eq!(Source::from_output(Some(&Output { active: false, ..a })), None);
    }

    #[test]
    fn routes_framed_video_separately_and_preserves_source_aspect_ratio() {
        let src = Source::from_output(Some(&output("Virtual-1", 1024))).unwrap();
        let args = src.recorder_args();
        assert!(args.windows(2).any(|p| p == ["--output", "Virtual-1"]));
        assert!(args.windows(2).any(|p| p == ["--file", "pipe:3"]));
        assert!(args.windows(2).any(|p| p == ["--muxer", "avi"]));
        assert!(args.iter().any(|arg| arg.ends_with(":fps=60/1")));
        assert!(FILTER.contains("force_original_aspect_ratio=decrease"));
        assert!(FILTER.contains("pad=1920:1080"));
        assert!(!args.contains(&"--audio"));
        assert!(!args.contains(&"--no-damage"));
        assert!(!args.contains(&"--framerate"));
    }
}
