use crate::clockservice::{ClockService, SessionParams};

use rusty_link::AblLink;
use std::{
    sync::{atomic::AtomicBool, Arc, Mutex},
    time::Instant,
};

/// Builder for ClockService.
pub struct ClockServiceBuilder {
    session_params: SessionParams,
    ppqn: u8,
    is_sending_ticks: bool,
    beat_buffer_size: usize,
    tick_buffer_size: usize,
    enable_start_stop_sync: bool,
}

impl ClockServiceBuilder {
    // All the defaults are set here.
    pub fn new() -> Self {
        Self {
            session_params: SessionParams {
                tempo: 120.0, // default tempo in bpm
                quantum: 4.0, // default quantum in beats
                link_is_playing: false,
            },
            ppqn: 24, // 24 is the default PPQN (same as MIDI)
            is_sending_ticks: false,
            enable_start_stop_sync: false,
            beat_buffer_size: 64,
            tick_buffer_size: 64,
        }
    }

    /// Set the initial tempo in bpm. This will be overridden if joining an existing Link session.
    pub fn tempo(mut self, tempo: f64) -> Self {
        self.session_params.tempo = tempo;
        self
    }

    /// Set the number of beats per phase reset.
    pub fn quantum(mut self, quantum: f64) -> Self {
        self.session_params.quantum = quantum;
        self
    }

    /// Enable start/stop sync with other devices.
    /// - If enabled, the clock service will start the Link session in sync with other devices.
    /// - Default is false -- the clock service will be independent of other devices
    pub fn enable_start_stop_sync(mut self) -> Self {
        self.enable_start_stop_sync = true;
        self
    }

    /// Set the pulses per quarter note.
    pub fn ppqn(mut self, ppqn: u8) -> Self {
        self.ppqn = ppqn;
        self
    }

    /// Enable sending tick events to the main thread.
    /// - Default: false -- only beats are sent.
    pub fn enable_ticks(mut self) -> Self {
        self.is_sending_ticks = true;
        self
    }

    /// Set the buffer size for the beat channel.
    pub fn beat_buffer_size(mut self, size: usize) -> Self {
        self.beat_buffer_size = size;
        self
    }

    /// Set the buffer size for the tick channel.
    pub fn tick_buffer_size(mut self, size: usize) -> Self {
        self.tick_buffer_size = size;
        self
    }

    /// Build the ClockService.
    pub fn build(self) -> ClockService {
        let link = Arc::new(AblLink::new(self.session_params.tempo));
        let instant_anchor = Instant::now();
        let link_anchor = link.clock_micros();

        let clock = ClockService {
            link,
            session_params_shared: Arc::new(Mutex::new(self.session_params)),
            start_stop_sync_enabled: Arc::new(AtomicBool::new(self.enable_start_stop_sync)),
            clock_is_running: Arc::new(AtomicBool::new(false)),
            ppqn: self.ppqn,
            is_sending_ticks: self.is_sending_ticks,
            beat_callback: None,
            beat_tx: None,
            beat_rx: None,
            beat_buffer_size: self.beat_buffer_size,
            tick_tx: None,
            tick_rx: None,
            tick_buffer_size: self.tick_buffer_size,
            worker_join: None,
            control_tx: None,
            link_anchor,
            instant_anchor,
        };

        clock.link.enable(true);

        clock
            .link
            .enable_start_stop_sync(self.enable_start_stop_sync);

        clock
    }
}

impl Default for ClockServiceBuilder {
    /// Create a new ClockServiceBuilder with default values
    fn default() -> Self {
        Self::new()
    }
}
