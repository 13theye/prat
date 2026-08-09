//! A fast, accurate, and thread-safe musical clock for creative coding.
//!
//! Prat wraps [Ableton Link](https://www.ableton.com/en/link/) in a simple interface
//! that emits beat subdivision events from a real-time-priority thread. It auto-discovers
//! other Link peers on the local network, keeping tempo in sync across applications.
//!
//! # Quick start
//!
//! ```no_run
//! use prat::{ClockService, BeatSubdivision};
//!
//! let mut clock = ClockService::with().tempo(120.0).build();
//! clock.start_service().unwrap();
//! clock.start_clock().unwrap();
//!
//! let mut beat_rx = clock.subscribe_to_beat_events().unwrap();
//!
//! while let Ok(beat_event) = beat_rx.try_recv() {
//!     if beat_event.subdivisions.contains(&BeatSubdivision::Quarter) {
//!         // quarter note pulse
//!     }
//! }
//! ```

mod builder;
mod clockservice;
mod types;
mod worker;

//re-exporting Prat types for external use
pub use builder::ClockServiceBuilder;
pub use clockservice::{ClockService, WorkerHandle};
pub use types::{BeatEvent, BeatSubdivision, TickEvent};
