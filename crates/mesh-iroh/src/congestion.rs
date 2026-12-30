//! Congestion control for game traffic: BBR3 with a floor under it.
//!
//! A race sends a steady, small stream (about 20 KB/s from a host to each peer), and both
//! stock controllers can delay it although the link has room:
//! - CUBIC, iroh's default, reads random packet loss as congestion. On a lossy, long path its
//!   window falls below what the host sends and kart state waits in the send queue.
//! - BBR3 ignores random loss, but it learns the link's speed from what was sent. A race never
//!   fills the link, so the estimate can settle near the race's own rate and hold packets back
//!   even on a good connection.
//!
//! The floor is what a race needs with room to spare, and little enough for a slow uplink.
//! Above it BBR3 decides alone.

use std::any::Any;
use std::sync::Arc;
use std::time::{Duration, Instant};

use noq_proto::congestion::{Bbr3Config, Controller, ControllerFactory, ControllerMetrics};
use noq_proto::RttEstimator;

/// Bytes that may always be in flight: a host's stream over a 500 ms round trip, and more.
pub const MIN_WINDOW: u64 = 16 * 1024;
/// Bytes per second that are never held back: about three times a host's stream to one peer.
pub const MIN_PACING_RATE: u64 = 64 * 1024;

/// Builds the controller of every connection path.
#[derive(Debug, Default)]
pub(crate) struct GameCongestion(Arc<Bbr3Config>);

impl ControllerFactory for GameCongestion {
    fn build(self: Arc<Self>, now: Instant, current_mtu: u16) -> Box<dyn Controller> {
        Box::new(Floored(self.0.clone().build(now, current_mtu)))
    }
}

/// `inner`, except that its window and pacing rate never go below the floor.
#[derive(Debug)]
struct Floored(Box<dyn Controller>);

impl Controller for Floored {
    fn window(&self) -> u64 {
        self.0.window().max(MIN_WINDOW)
    }

    fn metrics(&self) -> ControllerMetrics {
        let mut metrics = self.0.metrics();
        metrics.congestion_window = metrics.congestion_window.max(MIN_WINDOW);
        metrics.pacing_rate = metrics.pacing_rate.map(|rate| rate.max(MIN_PACING_RATE));
        metrics
    }

    // Everything below only passes through. A method the trait gives a default body must be
    // listed too, or BBR3 would silently stop hearing about it.
    fn on_sent(&mut self, now: Instant, bytes: u64, largest_pn: u64) {
        self.0.on_sent(now, bytes, largest_pn)
    }
    fn on_packet_sent(&mut self, now: Instant, bytes: u16, pn: u64) {
        self.0.on_packet_sent(now, bytes, pn)
    }
    fn on_cwnd_limited(&mut self) {
        self.0.on_cwnd_limited()
    }
    fn on_ack(
        &mut self,
        now: Instant,
        sent: Instant,
        bytes: u64,
        pn: u64,
        app_limited: bool,
        rtt: &RttEstimator,
    ) {
        self.0.on_ack(now, sent, bytes, pn, app_limited, rtt)
    }
    fn on_end_acks(
        &mut self,
        now: Instant,
        in_flight: u64,
        app_limited: bool,
        largest_packet_num_acked: Option<u64>,
    ) {
        self.0
            .on_end_acks(now, in_flight, app_limited, largest_packet_num_acked)
    }
    fn on_congestion_event(
        &mut self,
        now: Instant,
        sent: Instant,
        is_persistent_congestion: bool,
        is_ecn: bool,
        lost_bytes: u64,
        largest_lost_pn: u64,
    ) {
        self.0.on_congestion_event(
            now,
            sent,
            is_persistent_congestion,
            is_ecn,
            lost_bytes,
            largest_lost_pn,
        )
    }
    fn on_packet_lost(&mut self, lost_bytes: u16, pn: u64, now: Instant) {
        self.0.on_packet_lost(lost_bytes, pn, now)
    }
    fn on_spurious_congestion_event(&mut self) {
        self.0.on_spurious_congestion_event()
    }
    fn on_mtu_update(&mut self, new_mtu: u16) {
        self.0.on_mtu_update(new_mtu)
    }
    fn on_ack_frequency_update(
        &mut self,
        ack_eliciting_threshold: u64,
        requested_max_ack_delay: Duration,
    ) {
        self.0
            .on_ack_frequency_update(ack_eliciting_threshold, requested_max_ack_delay)
    }
    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(Self(self.0.clone_box()))
    }
    fn initial_window(&self) -> u64 {
        self.0.initial_window()
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self.0.into_any()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noq_proto::congestion::Bbr3;

    /// A controller that reports a fixed window and pacing rate.
    #[derive(Debug, Clone)]
    struct Fixed(u64, Option<u64>);
    impl Controller for Fixed {
        fn on_congestion_event(
            &mut self,
            _: Instant,
            _: Instant,
            _: bool,
            _: bool,
            _: u64,
            _: u64,
        ) {
        }
        fn on_mtu_update(&mut self, _: u16) {}
        fn window(&self) -> u64 {
            self.0
        }
        fn metrics(&self) -> ControllerMetrics {
            let mut metrics = ControllerMetrics::default();
            metrics.congestion_window = self.0;
            metrics.pacing_rate = self.1;
            metrics
        }
        fn clone_box(&self) -> Box<dyn Controller> {
            Box::new(self.clone())
        }
        fn initial_window(&self) -> u64 {
            self.0
        }
        fn into_any(self: Box<Self>) -> Box<dyn Any> {
            self
        }
    }

    fn seen(window: u64, rate: Option<u64>) -> (u64, u64, Option<u64>) {
        let c = Floored(Box::new(Fixed(window, rate))).clone_box();
        let m = c.metrics();
        (c.window(), m.congestion_window, m.pacing_rate)
    }

    #[test]
    fn a_low_estimate_is_raised_to_the_floor() {
        assert_eq!(
            seen(2400, Some(9000)),
            (MIN_WINDOW, MIN_WINDOW, Some(MIN_PACING_RATE))
        );
    }

    #[test]
    fn above_the_floor_the_controller_decides_alone() {
        assert_eq!(
            seen(1 << 20, Some(1 << 22)),
            (1 << 20, 1 << 20, Some(1 << 22))
        );
        assert_eq!(seen(1 << 20, None), (1 << 20, 1 << 20, None));
    }

    #[test]
    fn connections_run_bbr3() {
        let c = Arc::new(GameCongestion::default()).build(Instant::now(), 1200);
        assert!(c.into_any().downcast::<Bbr3>().is_ok());
    }
}
