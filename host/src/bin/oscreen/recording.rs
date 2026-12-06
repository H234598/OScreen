use std::{future, process::{ExitStatus, Stdio}};

use anyhow::{Context, Result};
use tokio::process::{Child, Command};

use super::{Extent, Output};

const FILTER: &str = concat!(
    "scale=1920:1080:force_original_aspect_ratio=decrease:force_divisible_by=2,",
    "pad=1920:1080:(ow-iw)/2:(oh-ih)/2,setsar=1"
);
// libav writes Annex B to FD 3. Keep all recorder diagnostics on stderr.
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
            "--muxer", "h264",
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
    child: Child,
}

impl Recording {
    pub fn start(source: Source) -> Result<Self> {
        let child = Command::new("/bin/sh")
            .args(["-c", LAUNCH, "oscreen-capture"])
            .args(source.recorder_args())
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context("Start wf-recorder for OScreen")?;
        Ok(Self { source, child })
    }

    pub async fn stop(mut self) -> Result<()> {
        // Reap the old writer before a new encoder may write to the same FD.
        self.child.kill().await.context("Stop previous OScreen encoder")
    }
}

pub async fn exited(recording: &mut Option<Recording>) -> Result<ExitStatus> {
    match recording {
        Some(recording) => Ok(recording.child.wait().await?),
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
    fn routes_elementary_video_separately_and_preserves_source_aspect_ratio() {
        let src = Source::from_output(Some(&output("Virtual-1", 1024))).unwrap();
        let args = src.recorder_args();
        assert!(args.windows(2).any(|p| p == ["--output", "Virtual-1"]));
        assert!(args.windows(2).any(|p| p == ["--file", "pipe:3"]));
        assert!(args.windows(2).any(|p| p == ["--muxer", "h264"]));
        assert!(args.iter().any(|arg| arg.ends_with(":fps=60/1")));
        assert!(FILTER.contains("force_original_aspect_ratio=decrease"));
        assert!(FILTER.contains("pad=1920:1080"));
        assert!(!args.contains(&"--audio"));
        assert!(!args.contains(&"--no-damage"));
        assert!(!args.contains(&"--framerate"));
    }
}
