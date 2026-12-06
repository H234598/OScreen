use bytes::Bytes;
use tokio::sync::broadcast;

const LIVE_FRAMES: usize = 32;
const MAX_BOOTSTRAP_FRAMES: usize = 64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Frame {
    pub generation: u64,
    pub data: Bytes,
    pub keyframe: bool,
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
}

impl VideoFeed {
    pub fn new() -> Self {
        Self { tx: broadcast::channel(LIVE_FRAMES).0 }
    }

    pub fn reset(&self) -> u64 {
        0
    }

    pub fn publish(&self, _generation: u64, _data: Bytes) -> bool {
        false
    }

    pub fn subscribe(&self) -> Subscription {
        Subscription { bootstrap: Vec::new(), live: self.tx.subscribe() }
    }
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
        Frame { generation, data, keyframe }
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
}
