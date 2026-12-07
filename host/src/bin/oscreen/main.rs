mod recording;
mod sway;

use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{bail, ensure, Context, Result};
use bytes::Bytes;
use clap::Parser;
use serde::{Deserialize, Serialize};
use tokio::{
    signal::unix::{signal, SignalKind},
    time::{sleep, Instant},
};

use sway::Sway;
use uscreen::video_feed::VideoFeed;

const MODE: Extent = Extent { width: 1920, height: 1080 };
const LOGICAL: Extent = Extent { width: 1280, height: 720 };
const SCALE: f64 = 1.5;

#[derive(Parser)]
#[command(about = "Keep a virtual Sway display and report the active OScreen source")]
struct Args {
    /// Prefer this active physical connector. Otherwise use the first by name.
    #[arg(long)]
    primary: Option<String>,
    /// Print one state and exit. The virtual display remains in the session.
    #[arg(long)]
    once: bool,
    /// Write one 1920x1080 Annex B H.264 stream to stdout using wf-recorder.
    #[arg(long, conflicts_with = "once")]
    capture: bool,
    /// Write Android video packets to stdout for local testing, without a socket or ADB.
    #[arg(long, conflicts_with_all = ["once", "capture"])]
    capture_android: bool,
}

#[derive(PartialEq, Serialize)]
struct Status {
    virtual_output: String,
    source_kind: Option<&'static str>,
    source: Option<Output>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Extent {
    width: u32,
    height: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Output {
    name: String,
    active: bool,
    #[serde(default)]
    scale: Option<f64>,
    #[serde(default)]
    current_mode: Option<Extent>,
    #[serde(default)]
    rect: Option<Extent>,
}

fn is_headless(name: &str) -> bool {
    name.strip_prefix("HEADLESS-")
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
}

fn is_nested(name: &str) -> bool {
    name.starts_with("WL-") || name.starts_with("X11-")
}

fn is_physical(name: &str) -> bool {
    name != "FALLBACK" && !name.starts_with("HEADLESS-") && !is_nested(name)
}

fn select_source<'a>(
    outputs: &'a [Output],
    owned_headless: &str,
    preferred_physical: Option<&str>,
) -> Option<&'a Output> {
    let active_physical = || {
        outputs
            .iter()
            .filter(|output| output.active && is_physical(&output.name))
    };
    active_physical()
        .find(|output| Some(output.name.as_str()) == preferred_physical)
        .or_else(|| active_physical().min_by_key(|output| &output.name))
        .or_else(|| {
            outputs
                .iter()
                .find(|output| output.active && output.name == owned_headless)
        })
}

fn new_headless<'a>(
    before: &[Output],
    now: &'a [Output],
) -> Result<Option<&'a Output>, &'static str> {
    let mut added = now.iter().filter(|output| {
        is_headless(&output.name) && !before.iter().any(|old| old.name == output.name)
    });
    let first = added.next();
    if added.next().is_some() {
        return Err("Multiple new Sway headless outputs. Cannot identify OScreen's output.");
    }
    Ok(first)
}

fn ready(output: &Output) -> bool {
    output.active
        && output.scale == Some(SCALE)
        && output.current_mode.as_ref() == Some(&MODE)
        && output.rect.as_ref() == Some(&LOGICAL)
}

fn read_owned(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(name) => {
            let name = name.trim();
            ensure!(is_headless(name), "Invalid OScreen output identity in {}", path.display());
            Ok(Some(name.to_owned()))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context("Read OScreen display state"),
    }
}

async fn provision(sway: &Sway, before: &[Output], state: &Path) -> Result<String> {
    ensure!(
        !before.iter().any(|output| is_nested(&output.name)),
        "A nested Sway backend can create the wrong kind of output"
    );
    sway.command("create_output").await?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let now = sway.outputs().await?;
        if let Some(output) = new_headless(before, &now).map_err(anyhow::Error::msg)? {
            let staged = state.with_extension("new");
            fs::write(&staged, &output.name)?;
            fs::rename(staged, state)?;
            return Ok(output.name.clone());
        }
        if Instant::now() >= deadline {
            bail!("Sway did not create an identifiable headless output");
        }
        sleep(Duration::from_millis(40)).await;
    }
}

async fn ensure_display(
    sway: &Sway,
    state: &Path,
    owned: &mut Option<String>,
    mut outputs: Vec<Output>,
) -> Result<Vec<Output>> {
    if !owned.as_ref().is_some_and(|name| outputs.iter().any(|output| output.name == *name)) {
        *owned = Some(provision(sway, &outputs, state).await?);
        outputs = sway.outputs().await?;
    }
    let name = owned.as_deref().context("No OScreen output identity")?;
    let configured = |outputs: &[Output]| outputs.iter().any(|output| output.name == name && ready(output));
    if !configured(&outputs) {
        sway.command(&format!(
            "output {name} enable mode {}x{} scale {SCALE}",
            MODE.width, MODE.height
        ))
        .await?;
        let deadline = Instant::now() + Duration::from_secs(3);
        while !configured(&outputs) {
            if Instant::now() >= deadline {
                bail!("Sway did not confirm 1920x1080 at 150% for {name}");
            }
            outputs = sway.outputs().await?;
            if !configured(&outputs) {
                sleep(Duration::from_millis(40)).await;
            }
        }
    }
    Ok(outputs)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args = Args::parse();
    let sock = PathBuf::from(env::var_os("SWAYSOCK").context("Run inside a Sway session")?);
    let metadata = fs::metadata(&sock).context("Inspect Sway IPC socket")?;
    ensure!(metadata.file_type().is_socket(), "SWAYSOCK is not a socket");
    let runtime = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("No XDG_RUNTIME_DIR")?);
    let state = runtime.join(format!("oscreen-{:x}-{:x}.output", metadata.dev(), metadata.ino()));
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(state.with_extension("lock"))?;
    lock.try_lock().context("Acquire OScreen's per-session display lock")?;

    let sway = Sway(sock);
    let mut owned = read_owned(&state)?;
    let mut events = if args.once { None } else { Some(sway.events().await?) };
    let mut terminate = signal(SignalKind::terminate())?;
    let mut previous = None;
    let mut capture: Option<recording::Recording> = None;
    let capture_enabled = args.capture || args.capture_android;
    let feed = capture_enabled.then(|| Arc::new(VideoFeed::new()));
    let mut sink_status = feed.as_ref().map(|feed| {
        if args.capture_android {
            recording::android_stdout_consumer(feed)
        } else {
            recording::stdout_consumer(feed)
        }
    });
    loop {
        let before = sway.outputs().await?;
        let outputs = ensure_display(&sway, &state, &mut owned, before).await?;
        let name = owned.as_deref().context("Virtual display not ready")?;
        let source = select_source(&outputs, name, args.primary.as_deref()).cloned();
        let status = Status {
            virtual_output: name.to_owned(),
            source_kind: source.as_ref().map(|output| {
                if output.name == name { "virtual" } else { "physical" }
            }),
            source,
        };
        if previous.as_ref() != Some(&status) {
            if capture_enabled {
                let mut stderr = io::stderr().lock();
                serde_json::to_writer(&mut stderr, &status)?;
                writeln!(stderr)?;
                stderr.flush()?;
            } else {
                let mut stdout = io::stdout().lock();
                serde_json::to_writer(&mut stdout, &status)?;
                writeln!(stdout)?;
                stdout.flush()?;
            }
        }
        if let Some(feed) = &feed {
            let next = recording::Source::from_output(status.source.as_ref());
            if capture.as_ref().map(|recording| &recording.source) != next.as_ref() {
                let generation = feed.reset();
                if let Some(old) = capture.take() {
                    old.stop().await?;
                }
                capture = next.map(|source| recording::Recording::start(source, generation)).transpose()?;
            }
        }
        previous = Some(status);
        let Some(events) = events.as_mut() else { break };
        let changed = loop {
            tokio::select! {
                result = sway::next_output(events) => break result?,
                result = recording::read(&mut capture) => match result? {
                    recording::Read::Frames(generation, frames) => {
                        let feed = feed.as_ref().context("Missing OScreen video feed")?;
                        for frame in frames {
                            feed.publish(generation, Bytes::from(frame));
                        }
                    }
                    recording::Read::Exited(exit) => {
                        let old = capture.take().context("Missing exited OScreen encoder")?;
                        let latest = sway.outputs().await?;
                        let next = select_source(&latest, name, args.primary.as_deref());
                        if recording::Source::from_output(next).as_ref() == Some(&old.source) {
                            bail!("wf-recorder stopped on the active source: {exit}");
                        }
                        break true;
                    }
                },
                result = recording::stdout_closed(&mut sink_status) => {
                    result?;
                    break false;
                }
                _ = terminate.recv() => break false,
                _ = tokio::signal::ctrl_c() => break false,
            }
        };
        if !changed {
            break;
        }
    }
    if let Some(last) = capture {
        last.stop().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_capture_is_a_separate_live_output_mode() {
        assert!(Args::try_parse_from(["oscreen", "--capture-android"]).is_ok());
        assert!(Args::try_parse_from(["oscreen", "--capture-android", "--capture"]).is_err());
        assert!(Args::try_parse_from(["oscreen", "--capture-android", "--once"]).is_err());
    }

    fn output(name: &str, active: bool) -> Output {
        Output {
            name: name.into(),
            active,
            scale: Some(1.5),
            current_mode: Some(Extent { width: 1920, height: 1080 }),
            rect: Some(Extent { width: 1280, height: 720 }),
        }
    }

    fn name(output: Option<&Output>) -> Option<&str> {
        output.map(|output| output.name.as_str())
    }

    #[test]
    fn selects_owned_virtual_before_and_after_the_last_physical_output() {
        let mut outputs = [
            output("HEADLESS-2", true),
            output("HEADLESS-1", true),
            output("DP-1", false),
        ];
        assert_eq!(name(select_source(&outputs, "HEADLESS-1", None)), Some("HEADLESS-1"));
        outputs[2].active = true;
        assert_eq!(name(select_source(&outputs, "HEADLESS-1", None)), Some("DP-1"));
        outputs[2].active = false;
        assert_eq!(name(select_source(&outputs, "HEADLESS-1", None)), Some("HEADLESS-1"));
    }

    #[test]
    fn configured_physical_wins_otherwise_fallback_is_order_independent() {
        let outputs = [
            output("HDMI-A-1", true),
            output("DP-2", true),
            output("HEADLESS-1", true),
        ];
        assert_eq!(name(select_source(&outputs, "HEADLESS-1", Some("HDMI-A-1"))), Some("HDMI-A-1"));
        assert_eq!(name(select_source(&outputs, "HEADLESS-1", Some("DP-9"))), Some("DP-2"));
    }

    #[test]
    fn no_source_when_own_virtual_is_unavailable_and_only_foreign_virtuals_exist() {
        let outputs = [
            output("HEADLESS-1", false),
            output("HEADLESS-2", true),
            output("FALLBACK", true),
            output("WL-1", true),
            output("X11-1", true),
        ];
        assert_eq!(select_source(&outputs, "HEADLESS-1", Some("WL-1")), None);
    }

    #[test]
    fn claims_only_one_new_real_headless_output() {
        let before = [output("HEADLESS-4", true), output("DP-1", true)];
        let after = [
            before[0].clone(),
            output("WL-1", true),
            output("HEADLESS-5", true),
            output("HEADLESS-not-a-connector", true),
        ];
        assert_eq!(name(new_headless(&before, &after).unwrap()), Some("HEADLESS-5"));
        assert_eq!(new_headless(&before, &after[..2]).unwrap(), None);
        assert!(new_headless(&before, &[output("HEADLESS-5", true), output("HEADLESS-6", true)]).is_err());
    }

    #[test]
    fn ready_requires_confirmed_physical_mode_scale_and_logical_size() {
        let valid = output("HEADLESS-1", true);
        assert!(ready(&valid));
        assert!(!ready(&Output { active: false, ..valid.clone() }));
        assert!(!ready(&Output { scale: Some(1.0), ..valid.clone() }));
        assert!(!ready(&Output { current_mode: None, ..valid.clone() }));
        assert!(!ready(&Output { rect: None, ..valid }));
    }
}
