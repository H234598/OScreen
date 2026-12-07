use std::{io, mem, sync::{Arc, Mutex}};

use bytes::Bytes;
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::sync::broadcast;

const LIVE_FRAMES: usize = 32;
const MAX_BOOTSTRAP_FRAMES: usize = 64;
const MAX_BOOTSTRAP_BYTES: usize = 16 * 1024 * 1024;
// The Android frame size limit also counts the four-byte wire sequence.
const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024 - 4;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Frame {
    pub generation: u64,
    pub data: Bytes,
    /// An IDR carrying SPS and PPS, usable as the start of a new decoder.
    pub keyframe: bool,
    decoder_config: Option<Bytes>,
}

impl Frame {
    /// Annex B SPS and PPS for the receiver's codec configuration packet.
    pub fn decoder_config(&self) -> Option<&[u8]> {
        self.decoder_config.as_deref()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Event {
    Reset(u64),
    Frame(Frame),
}

pub struct Subscription {
    pub bootstrap: Vec<Frame>,
    pub live: broadcast::Receiver<Event>,
}

pub struct VideoFeed {
    tx: broadcast::Sender<Event>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    generation: u64,
    started: bool,
    bootstrap: Vec<Frame>,
    bootstrap_bytes: usize,
}

impl State {
    fn clear_bootstrap(&mut self) {
        self.bootstrap.clear();
        self.bootstrap_bytes = 0;
    }

    fn remember(&mut self, frame: &Frame) {
        if frame.keyframe {
            self.clear_bootstrap();
        } else if self.bootstrap.is_empty() {
            return;
        }
        let frame_bytes = frame.data.len() + frame.decoder_config().map_or(0, <[u8]>::len);
        if self.bootstrap.len() == MAX_BOOTSTRAP_FRAMES
            || self.bootstrap_bytes + frame_bytes > MAX_BOOTSTRAP_BYTES
        {
            self.clear_bootstrap();
        } else {
            self.bootstrap_bytes += frame_bytes;
            self.bootstrap.push(frame.clone());
        }
    }
}

fn h264_access_unit(data: &[u8]) -> (u32, Vec<&[u8]>) {
    // Both three- and four-byte Annex B markers end in the same three bytes.
    let mut units = data
        .windows(4)
        .enumerate()
        .filter(|(_, window)| window[..3] == [0, 0, 1])
        .map(|(index, window)| {
            let prefix = index - usize::from(index > 0 && data[index - 1] == 0);
            (prefix, window[3] & 31)
        })
        .peekable();
    let mut flags = 0;
    let mut config = Vec::new();
    while let Some((start, kind)) = units.next() {
        flags |= 1 << kind;
        if matches!(kind, 7 | 8) {
            let end = units.peek().map_or(data.len(), |&(next, _)| next);
            config.push(&data[start..end]);
        }
    }
    (flags, config)
}

impl VideoFeed {
    pub fn new() -> Self {
        Self {
            tx: broadcast::channel(LIVE_FRAMES).0,
            state: Mutex::new(State::default()),
        }
    }

    pub fn reset(&self) -> u64 {
        let mut state = self.state.lock().expect("video feed lock poisoned");
        state.generation += 1;
        state.started = false;
        state.clear_bootstrap();
        let _ = self.tx.send(Event::Reset(state.generation));
        state.generation
    }

    pub fn publish(&self, generation: u64, data: Bytes) -> bool {
        const VCL: u32 = 0b11_1110;
        const JOINABLE: u32 = (1 << 5) | (1 << 7) | (1 << 8);
        if data.len() > MAX_FRAME_BYTES {
            return false;
        }
        let (flags, config) = h264_access_unit(&data);
        let keyframe = flags & JOINABLE == JOINABLE;
        let decoder_config = keyframe.then(|| Bytes::from(config.concat()));
        let mut state = self.state.lock().expect("video feed lock poisoned");
        if generation != state.generation || flags & VCL == 0 || (!state.started && !keyframe) {
            return false;
        }
        state.started = true;
        let frame = Frame { generation, data, keyframe, decoder_config };
        state.remember(&frame);
        let _ = self.tx.send(Event::Frame(frame));
        true
    }

    pub fn subscribe(&self) -> Subscription {
        // Take the bootstrap and subscribe atomically relative to publishers.
        let state = self.state.lock().expect("video feed lock poisoned");
        Subscription {
            bootstrap: state.bootstrap.clone(),
            live: self.tx.subscribe(),
        }
    }

    /// Write one independent Android video stream to an already selected sink.
    /// The caller owns transport setup, authorization, write deadlines, and cancellation.
    pub async fn write_android(self: Arc<Self>, output: &mut (impl AsyncWrite + Unpin)) -> io::Result<()> {
        use broadcast::error::RecvError;

        let mut subscription = self.subscribe();
        let mut bootstrap = mem::take(&mut subscription.bootstrap).into_iter();
        let feed = Arc::downgrade(&self);
        drop(self);
        let current_generation = || {
            let source = feed.upgrade()?;
            let generation = source.state.lock().expect("video feed lock poisoned").generation;
            Some(generation)
        };

        let mut ready = None;
        let mut sequence = 0u32;
        loop {
            let frame = if let Some(frame) = bootstrap.next() {
                frame
            } else {
                match subscription.live.recv().await {
                    Ok(Event::Frame(frame)) => frame,
                    Ok(Event::Reset(_)) => {
                        ready = None;
                        continue;
                    }
                    Err(RecvError::Lagged(_)) => {
                        let Some(source) = feed.upgrade() else { return Ok(()) };
                        subscription = source.subscribe();
                        bootstrap = mem::take(&mut subscription.bootstrap).into_iter();
                        ready = None;
                        continue;
                    }
                    Err(RecvError::Closed) => return Ok(()),
                }
            };

            let generation = Some(frame.generation);
            if current_generation() != generation {
                ready = None;
                continue;
            }
            if ready != generation {
                let Some(config) = frame.decoder_config() else { continue };
                write_android_packet(output, None, config).await?;
                ready = generation;
                if current_generation() != generation {
                    ready = None;
                    continue;
                }
            }
            write_android_packet(output, Some(sequence), &frame.data).await?;
            output.flush().await?;
            sequence = sequence.wrapping_add(1);
        }
    }
}

async fn write_android_packet(
    output: &mut (impl AsyncWrite + Unpin),
    sequence: Option<u32>,
    payload: &[u8],
) -> io::Result<()> {
    let mut header = [0; 9];
    let header_len = if let Some(sequence) = sequence {
        header[4] = 1;
        header[5..9].copy_from_slice(&sequence.to_be_bytes());
        9
    } else {
        5
    };
    let body_len = (header_len - 4 + payload.len()) as u32;
    header[..4].copy_from_slice(&body_len.to_be_bytes());
    output.write_all(&header[..header_len]).await?;
    output.write_all(payload).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Bytes {
        Bytes::from_static(&[0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 1, 0, 0, 1, 0x65, 1])
    }

    fn delta() -> Bytes {
        Bytes::from_static(&[0, 0, 1, 0x41, 1])
    }

    fn frame(generation: u64, data: Bytes, keyframe: bool) -> Frame {
        let decoder_config = keyframe.then(|| Bytes::from_static(&[0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 1]));
        Frame { generation, data, keyframe, decoder_config }
    }

    #[test]
    fn late_join_gets_the_current_decodable_picture_without_a_redraw() {
        let feed = VideoFeed::new();
        let generation = feed.reset();
        assert!(feed.publish(generation, key()));
        assert!(feed.publish(generation, delta()));
        let mut joined = feed.subscribe();
        assert_eq!(joined.bootstrap, [frame(generation, key(), true), frame(generation, delta(), false)]);
        assert!(matches!(joined.live.try_recv(), Err(broadcast::error::TryRecvError::Empty)));
        assert!(feed.publish(generation, delta()));
        assert_eq!(joined.live.try_recv().unwrap(), Event::Frame(frame(generation, delta(), false)));
    }

    #[test]
    fn resets_cache_and_rejects_previous_source_packets() {
        let feed = VideoFeed::new();
        let old = feed.reset();
        assert!(feed.publish(old, key()));
        let mut before_switch = feed.subscribe();
        let new = feed.reset();
        assert_ne!(old, new);
        assert_eq!(before_switch.live.try_recv().unwrap(), Event::Reset(new));
        assert!(!feed.publish(old, key()));
        assert!(!feed.publish(new, delta()));
        assert!(feed.subscribe().bootstrap.is_empty());
        assert!(feed.publish(new, key()));
        assert_eq!(feed.subscribe().bootstrap, [frame(new, key(), true)]);
    }

    #[test]
    fn decoder_config_tracks_the_source_and_excludes_picture_data() {
        let feed = VideoFeed::new();
        let old = feed.reset();
        assert!(feed.publish(old, key()));
        let mut existing = feed.subscribe();
        let new = feed.reset();
        assert_eq!(existing.live.try_recv().unwrap(), Event::Reset(new));
        assert!(feed.subscribe().bootstrap.is_empty());

        let changed = Bytes::from_static(&[
            0, 0, 1, 0x09, 0x10, // access-unit delimiter
            0, 0, 1, 0x67, 0x42, // SPS
            0, 0, 0, 1, 0x68, 0xce, // PPS
            0, 0, 1, 0x65, 0x88, // IDR
        ]);
        assert!(feed.publish(new, changed.clone()));
        assert!(feed.publish(new, delta()));
        let expected = [0, 0, 1, 0x67, 0x42, 0, 0, 0, 1, 0x68, 0xce];
        let later = feed.subscribe();
        assert_eq!(later.bootstrap[0].decoder_config(), Some(expected.as_slice()));
        assert_eq!(later.bootstrap[0].data, changed);
        assert_eq!(later.bootstrap[1].decoder_config(), None);
        let Event::Frame(live) = existing.live.try_recv().unwrap() else { panic!("expected a frame") };
        assert_eq!(live.decoder_config(), Some(expected.as_slice()));
    }

    #[test]
    fn maximum_frame_payload_leaves_room_for_the_wire_sequence() {
        let feed = VideoFeed::new();
        let generation = feed.reset();
        assert!(feed.publish(generation, key()));
        let mut bytes = delta().to_vec();
        // Android allows 8 MiB plus a type byte per packet body, including a
        // four-byte sequence number on frame packets.
        bytes.resize(8 * 1024 * 1024 - 4, 0x55);
        assert!(feed.publish(generation, Bytes::copy_from_slice(&bytes)));
        bytes.push(0x55);
        assert!(!feed.publish(generation, Bytes::from(bytes)));
    }

    #[test]
    fn a_lagging_receiver_does_not_hold_up_another_receiver() {
        let feed = VideoFeed::new();
        let generation = feed.reset();
        let mut slow = feed.subscribe();
        let mut fast = feed.subscribe();
        assert!(feed.publish(generation, key()));
        assert_eq!(fast.live.try_recv().unwrap(), Event::Frame(frame(generation, key(), true)));
        for _ in 0..(LIVE_FRAMES + 1) {
            assert!(feed.publish(generation, delta()));
            assert_eq!(fast.live.try_recv().unwrap(), Event::Frame(frame(generation, delta(), false)));
        }
        assert!(matches!(slow.live.try_recv(), Err(broadcast::error::TryRecvError::Lagged(_))));
        assert!(feed.subscribe().bootstrap[0].keyframe);
    }

    #[test]
    fn an_overflowed_bootstrap_never_joins_on_a_delta_frame() {
        let feed = VideoFeed::new();
        let generation = feed.reset();
        assert!(feed.publish(generation, key()));
        for _ in 0..MAX_BOOTSTRAP_FRAMES {
            assert!(feed.publish(generation, delta()));
        }
        assert!(feed.subscribe().bootstrap.is_empty());
        assert!(feed.publish(generation, key()));
        assert_eq!(feed.subscribe().bootstrap, [frame(generation, key(), true)]);
    }

    async fn read_body(input: &mut tokio::io::DuplexStream) -> Vec<u8> {
        use tokio::{io::AsyncReadExt, time::{timeout, Duration}};
        timeout(Duration::from_secs(2), async {
            let size = input.read_u32().await.expect("expected a video packet length");
            assert!((1..=64).contains(&size), "unexpected test packet size {size}");
            let mut body = vec![0; size as usize];
            input.read_exact(&mut body).await.expect("expected a complete video packet");
            body
        }).await.expect("video packet did not arrive")
    }

    fn receiver(feed: &Arc<VideoFeed>, buffer: usize) -> tokio::io::DuplexStream {
        let feed = Arc::clone(feed);
        let (mut output, input) = tokio::io::duplex(buffer);
        tokio::spawn(async move { let _ = feed.write_android(&mut output).await; });
        input
    }

    #[tokio::test]
    async fn android_late_join_sends_decoder_config_before_frames_without_waiting_for_a_redraw() {
        let feed = Arc::new(VideoFeed::new());
        let generation = feed.reset();
        assert!(feed.publish(generation, key()));
        assert!(feed.publish(generation, delta()));
        let mut input = receiver(&feed, 64);
        assert_eq!(read_body(&mut input).await, [0, 0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 1]);
        assert_eq!(read_body(&mut input).await, [1, 0, 0, 0, 0, 0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 1, 0, 0, 1, 0x65, 1]);
        assert_eq!(read_body(&mut input).await, [1, 0, 0, 0, 1, 0, 0, 1, 0x41, 1]);
    }

    #[tokio::test]
    async fn android_slow_receiver_can_restart_on_the_new_source_without_stalling_another() {
        let feed = Arc::new(VideoFeed::new());
        let old = feed.reset();
        assert!(feed.publish(old, key()));
        let mut slow = receiver(&feed, 16);
        assert_eq!(read_body(&mut slow).await, [0, 0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 1]);
        use tokio::io::AsyncReadExt;
        let mut in_flight = [0; 5];
        tokio::time::timeout(std::time::Duration::from_secs(2), slow.read_exact(&mut in_flight)).await.unwrap().unwrap();
        assert_eq!(in_flight, [0, 0, 0, 21, 1]);
        for _ in 0..(LIVE_FRAMES + 1) {
            assert!(feed.publish(old, delta()));
        }
        let new = feed.reset();
        let changed = Bytes::from_static(&[0, 0, 1, 0x67, 2, 0, 0, 1, 0x68, 3, 0, 0, 1, 0x65, 4]);
        assert!(feed.publish(new, changed));
        let mut fresh = receiver(&feed, 64);
        let config = [0, 0, 0, 1, 0x67, 2, 0, 0, 1, 0x68, 3];
        assert_eq!(read_body(&mut fresh).await, config);
        assert_eq!(read_body(&mut fresh).await, [1, 0, 0, 0, 0, 0, 0, 1, 0x67, 2, 0, 0, 1, 0x68, 3, 0, 0, 1, 0x65, 4]);

        let mut rest = [0; 20];
        tokio::time::timeout(std::time::Duration::from_secs(2), slow.read_exact(&mut rest)).await.unwrap().unwrap();
        assert_eq!(&rest[..4], &[0, 0, 0, 0]);
        assert_eq!(&rest[4..], key().as_ref());
        assert_eq!(read_body(&mut slow).await, config);
        assert_eq!(read_body(&mut slow).await, [1, 0, 0, 0, 1, 0, 0, 1, 0x67, 2, 0, 0, 1, 0x68, 3, 0, 0, 1, 0x65, 4]);
    }
}
