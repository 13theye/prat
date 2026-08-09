//! The process responsible for precise timing via Ableton Link
use crate::{
    clockservice::SessionParams,
    types::{BeatEvent, BeatSubdivision, TickEvent},
};
use log::{debug, info, warn};

use rusty_link::{AblLink, SessionState};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, TryLockError,
    },
    thread::{self},
    time::Duration,
};
use tokio::sync::broadcast;

/// Commands that can be sent to the worker:
///
/// - Start - start the clock (and transport if link is enabled)
/// - Stop - stop the clock (and transport if link is enabled)
/// - SetTempo(f64) -- set the tempo
/// - SetQuantum(f64) -- set the quantum
/// - FollowLinkTempo(f64) -- follow the tempo of the Link session
/// - Shutdown -- shutdown the clock service
#[derive(Debug, Clone, Copy)]
pub(crate) enum WorkerCommand {
    Start,
    Stop,
    SetLinkTempo(f64),
    SetQuantum(f64),
    Shutdown,
}

/// The state of the worker.
pub(crate) struct WorkerState {
    link: Arc<AblLink>,
    session_state: SessionState,

    // Shareable State
    session_params_shared: Arc<Mutex<SessionParams>>,
    start_stop_sync_enabled: Arc<AtomicBool>,
    clock_is_running: Arc<AtomicBool>,

    // clock state
    last_subdivision_counts: Vec<u64>,
    last_beat: f64,
    start_time: i64,          // measured unix timestamp in microseconds
    last_tick_host_time: i64, // measured last time we received a tick from the host (unix timestamp in microseconds)
    ticks_sent: u64,          // number of ticks sent as TickEvents

    // High-resolution timing
    target_interval: f64, // computed microseconds per tick, kept as f64 to avoid truncation accumulation
    next_tick_time: i64,  // next tick time in as unix timestamp in microseconds
    grid_origin: i64,     // anchor time for tick grid, reset on start and tempo change
    ticks_elapsed: u64,   // ticks processed since last grid_origin, used to compute next_tick_time
}

pub(crate) struct Worker {
    // Configuration (from current params)
    pub(crate) ppqn: u8,
    pub(crate) is_sending_ticks: bool,

    // State
    pub(crate) state: WorkerState,

    // Output channels
    pub(crate) beat_tx: broadcast::Sender<BeatEvent>,
    pub(crate) tick_tx: broadcast::Sender<TickEvent>,

    // Command receiver channel
    pub(crate) control_rx: broadcast::Receiver<WorkerCommand>,
}

impl Worker {
    pub(crate) fn run(&mut self) {
        info!("Starting Worker loop...");

        loop {
            // First, capture the session state from Ableton Link audio thread
            self.state
                .link
                .capture_audio_session_state(&mut self.state.session_state);

            // Process commands from the control channel (non-blocking)
            // Audio session state captured above is used in the commands.
            while let Ok(command) = self.control_rx.try_recv() {
                match command {
                    WorkerCommand::Start => self.command_start(),
                    WorkerCommand::Stop => self.command_stop(),
                    WorkerCommand::SetLinkTempo(tempo) => self.command_set_tempo(tempo),
                    WorkerCommand::SetQuantum(quantum) => self.command_set_quantum(quantum),
                    WorkerCommand::Shutdown => return,
                }
            }

            // Load the result of any start/stop commands
            let clock_is_running = self.state.clock_is_running.load(Ordering::SeqCst);

            // Monitor session state changes
            self.update_session_params(clock_is_running);

            // Get the current host time
            self.state.last_tick_host_time = self.state.link.clock_micros();

            // Check tick timing
            if clock_is_running && self.state.last_tick_host_time >= self.state.next_tick_time {
                // Update tick schedule and get tick queue
                let ticks_to_process = self.update_tick_schedule();
                self.state.ticks_elapsed += 1;

                // Advance tick grid without accumulating truncation error
                self.state.next_tick_time = self.state.grid_origin
                    + (self.state.ticks_elapsed as f64 * self.state.target_interval).round() as i64;

                // Emit beat events if any are triggered
                for _ in 0..ticks_to_process {
                    if let Some(beat_event) = self.get_beat_event() {
                        self.emit_beat_event(beat_event);
                    }
                }

                // Emit tick event if enabled
                if self.is_sending_ticks && self.state.last_beat > 0.0 {
                    self.emit_tick_event();
                }
            }

            // Precise sleep until next tick time
            if clock_is_running {
                let sleep_duration = self
                    .state
                    .next_tick_time
                    .saturating_sub(self.state.last_tick_host_time);
                if sleep_duration > 1000 {
                    thread::sleep(Duration::from_micros(sleep_duration as u64 - 500));
                // Wake slightly early
                } else {
                    std::hint::spin_loop();
                }
            } else {
                thread::sleep(Duration::from_millis(10)); // Idle sleep when not running
            }
        }
    }

    /// Update the tick schedule and return the number of ticks to process.
    /// Uses grid_origin and ticks_elapsed to compute catch-up count without accumulating error.
    fn update_tick_schedule(&mut self) -> i32 {
        let elapsed = (self.state.last_tick_host_time - self.state.grid_origin) as f64;
        let total_due = (elapsed / self.state.target_interval).floor() as u64 + 1;
        let ticks_to_process = total_due.saturating_sub(self.state.ticks_elapsed).max(1) as i32;

        if ticks_to_process > 1 {
            warn!(
                "Catching up {} ticks (system may be overloaded)",
                ticks_to_process
            );
        }

        ticks_to_process
    }

    /// Emit a beat event (non-blocking)
    fn emit_beat_event(&mut self, beat_event: BeatEvent) {
        // Emit a beat event (non-blocking)
        match self.beat_tx.send(beat_event) {
            Ok(_) => {}
            Err(_) => warn!("Beat channel is full, dropping beat event"),
        }
    }

    /// Emit a tick event (non-blocking)
    fn emit_tick_event(&mut self) {
        match self.tick_tx.send(TickEvent {
            tick_count: self.state.ticks_sent,
            tick_host_time: self.state.last_tick_host_time,
            next_tick_time: self.state.next_tick_time,
            secs_since_start: (self.state.last_tick_host_time - self.state.start_time) as f64
                / 1_000_000.0,
        }) {
            Ok(_) => {}
            Err(_) => warn!("Tick channel is full, dropping tick event"),
        }

        // Increment tick count
        self.state.ticks_sent += 1;
    }

    /// Detect beat subdivisions and build the BeatEvent
    fn get_beat_event(&mut self) -> Option<BeatEvent> {
        // Read quantum value from Session params
        let session_params = self.lock_params();
        let quantum = session_params.quantum;
        std::mem::drop(session_params);

        // Add 5µs to absorb sub-microsecond scheduling error from rounding tick
        // times to integer microseconds. Max scheduling error is 0.5µs; 5µs gives 10x headroom.
        const DETECTION_LOOKAHEAD_MICROS: i64 = 5;
        let detection_time = self.state.last_tick_host_time + DETECTION_LOOKAHEAD_MICROS;

        // Get current beat position from Link
        let beats = self
            .state
            .session_state
            .beat_at_time(detection_time, quantum);

        // Get current phase from Link
        let phase = self
            .state
            .session_state
            .phase_at_time(self.state.last_tick_host_time, quantum);

        let mut triggered_subdivisions = Vec::new();

        // Check for subdivisions if time has advanced
        if beats > self.state.last_beat {
            for subdivision in BeatSubdivision::all() {
                let current_subdivision_time = beats * subdivision.multiplier();
                let current_subdivision_count = current_subdivision_time.floor() as u64;
                let last_subdivision_count =
                    self.state.last_subdivision_counts[*subdivision as usize];

                if current_subdivision_count > last_subdivision_count {
                    triggered_subdivisions.push(*subdivision);
                }

                // Update the stored count
                self.state.last_subdivision_counts[*subdivision as usize] =
                    current_subdivision_count;
            }
        }

        self.state.last_beat = beats;

        if !triggered_subdivisions.is_empty() {
            Some(BeatEvent {
                subdivisions: triggered_subdivisions,
                subdivision_counts: self.state.last_subdivision_counts.clone(),
                beat: beats,
                phase,
                secs_since_start: (self.state.last_tick_host_time - self.state.start_time) as f64
                    / 1_000_000.0,
            })
        } else {
            None
        }
    }

    /// Blocking lock for SessionParams
    fn lock_params(&self) -> std::sync::MutexGuard<'_, SessionParams> {
        self.state.session_params_shared.lock().unwrap_or_else(|e| {
            warn!("Session params was poisoned. Reading anyway: {:?}", e);
            e.into_inner()
        })
    }

    /// Non-blocking lock for SessionParams
    fn try_lock_params(&self) -> Option<std::sync::MutexGuard<'_, SessionParams>> {
        match self.state.session_params_shared.try_lock() {
            Ok(lock) => Some(lock),
            Err(TryLockError::WouldBlock) => {
                warn!("Session params lock would block, aborting params update");
                None
            }
            Err(TryLockError::Poisoned(e)) => {
                warn!("Session params was poisoned. Reading anyway: {:?}", e);
                Some(e.into_inner())
            }
        }
    }

    /// Read the Link SessionState and update module SessionParams.
    /// Trigger tempo change or start/stop the clock if needed.
    fn update_session_params(&mut self, clock_is_running: bool) {
        let Some(mut session_params) = self.try_lock_params() else {
            return;
        };

        let mut tempo_changed = false;
        let mut link_is_playing_changed = false;

        // Update tempo
        let link_tempo = self.state.session_state.tempo();
        if link_tempo != session_params.tempo {
            session_params.tempo = link_tempo;
            tempo_changed = true;
        }

        // Update Link playing state
        let link_is_playing = self.state.session_state.is_playing();
        if link_is_playing != session_params.link_is_playing {
            session_params.link_is_playing = link_is_playing;
            link_is_playing_changed = true;
        }

        std::mem::drop(session_params);

        // Follow tempo if needed
        if tempo_changed {
            self.follow_tempo(link_tempo);
        }

        // Start/stop the clock if needed
        if link_is_playing_changed && self.state.start_stop_sync_enabled.load(Ordering::SeqCst) {
            if link_is_playing && !clock_is_running {
                info!("Link is playing, starting clock");
                self.command_start();
            } else if !link_is_playing && clock_is_running {
                info!("Link is not playing, stopping clock");
                self.command_stop();
            }
        }
    }

    /******************* Commands *******************/
    /// Start the clock with alignment to the Link session beat and phase, if already running
    fn command_start(&mut self) {
        let start_time = self.state.link.clock_micros();
        let num_peers = self.state.link.num_peers();
        debug!("Received Start command, {} peers in Session.", num_peers);

        let session_params = self.lock_params();

        let quantum = session_params.quantum;
        std::mem::drop(session_params);

        if num_peers == 0 {
            // No peers: Reset everything to start at beat 0, phase 0
            self.state.start_time = start_time;
            self.state.grid_origin = start_time;
            self.state.ticks_elapsed = 0;
            self.state.clock_is_running.store(true, Ordering::SeqCst);

            // When no peers, first tick comes at time = 0.0, so we start at 0.
            self.state.ticks_sent = 0;

            // Reset subdivision counts and beat tracking
            self.state.last_subdivision_counts = vec![0; BeatSubdivision::all().len()];
            self.state.last_beat = 0.0;

            // Reset the Link session to start at beat 0 immediately
            self.state
                .session_state
                .set_is_playing_and_request_beat_at_time(
                    true, start_time, 0.0, // Start at beat 0
                    quantum,
                );

            // Commit the session state to the Link audio thread
            self.state
                .link
                .commit_audio_session_state(&self.state.session_state);

            // Set the next tick time
            self.state.next_tick_time = start_time;
        } else {
            // Has peers: Quantized launching - wait for next quantum boundary
            // This ensures phase synchronization across all participants
            let current_beat = self.state.session_state.beat_at_time(start_time, quantum);

            // Calculate next quantum boundary for quantized launching
            let next_quantum_beat = (current_beat / quantum).ceil() * quantum;
            let next_quantum_time = self
                .state
                .session_state
                .time_at_beat(next_quantum_beat, quantum);

            // Set the actual start time to the next quantum boundary
            self.state.start_time = next_quantum_time;
            self.state.grid_origin = next_quantum_time;
            self.state.ticks_elapsed = 0;
            self.state.clock_is_running.store(true, Ordering::SeqCst);

            self.state.ticks_sent = 0;

            self.state.last_subdivision_counts = vec![0; BeatSubdivision::all().len()];
            self.state.last_beat = 0.0;

            // Don't reset the Link session - maintain existing timeline for phase sync
            self.state
                .session_state
                .set_is_playing_and_request_beat_at_time(true, self.state.start_time, 0.0, quantum);

            // Commit the session state to the Link audio thread
            self.state
                .link
                .commit_audio_session_state(&self.state.session_state);

            // Set the next tick time to the start time (quantum boundary)
            self.state.next_tick_time = self.state.start_time;
        }
    }

    /// Stop the clock
    fn command_stop(&mut self) {
        debug!("Received Stop command");

        // Stop the clock locally
        self.state.clock_is_running.store(false, Ordering::SeqCst);

        // Update the Link session to stop playing
        self.state
            .session_state
            .set_is_playing(false, self.state.link.clock_micros());
        self.state
            .link
            .commit_audio_session_state(&self.state.session_state);
    }

    /// Set Session tempo and Prat tick timing based on the new tempo
    fn command_set_tempo(&mut self, tempo: f64) {
        debug!("Received Set Tempo command: {} BPM", tempo);

        // Use audio thread capture for timing-critical operations
        self.state
            .link
            .capture_audio_session_state(&mut self.state.session_state);
        let host_time = self.state.link.clock_micros();
        self.state.session_state.set_tempo(tempo, host_time);
        self.state
            .link
            .commit_audio_session_state(&self.state.session_state);

        // Update timing interval and re-anchor grid at next scheduled tick
        self.state.target_interval = 60_000_000.0 / (tempo * self.ppqn as f64);
        self.state.grid_origin = self.state.next_tick_time;
        self.state.ticks_elapsed = 0;

        info!(
            "Set Session Tempo to {:.1} BPM, Tick interval set to: {:.3}ms",
            tempo,
            self.state.target_interval / 1000.0
        );
    }

    /// Set Prat quantum and timing interval based on the new quantum
    fn command_set_quantum(&mut self, new_quantum: f64) {
        debug!("Received Set Quantum command: {}", new_quantum);

        let mut session_params = self.lock_params();
        session_params.quantum = new_quantum;

        info!("Session quantum changed to {}", session_params.quantum);
    }

    /// Update tick interval based on the new tempo
    fn follow_tempo(&mut self, tempo: f64) {
        let old_interval = self.state.target_interval;
        self.state.target_interval = 60_000_000.0 / (tempo * self.ppqn as f64);

        // Adjust next tick time for new interval, then re-anchor grid there
        let new_next_tick = self.state.next_tick_time - old_interval.round() as i64
            + self.state.target_interval.round() as i64;
        self.state.next_tick_time = new_next_tick;
        self.state.grid_origin = new_next_tick;
        self.state.ticks_elapsed = 0;

        info!(
            "Following session tempo: {:.1} BPM. Tick interval set to: {:.3}ms",
            tempo,
            self.state.target_interval / 1000.0
        );
    }
}

impl WorkerState {
    pub(crate) fn new(
        link: Arc<AblLink>,
        session_params: Arc<Mutex<SessionParams>>,
        clock_is_running: Arc<AtomicBool>,
        start_stop_sync_enabled: Arc<AtomicBool>,
        ppqn: u8,
    ) -> Self {
        let session_params_local = session_params.lock().unwrap_or_else(|e| e.into_inner());

        let initial_target_interval = 60_000_000.0 / (session_params_local.tempo * ppqn as f64);

        info!(
            "Initial timing setup - Tempo: {:.1} BPM, PPQN: {}, Interval: {:.3}ms",
            session_params_local.tempo,
            ppqn,
            initial_target_interval / 1000.0
        );

        std::mem::drop(session_params_local);

        Self {
            link,
            session_params_shared: Arc::clone(&session_params),
            session_state: SessionState::new(),
            clock_is_running,
            start_stop_sync_enabled,
            last_subdivision_counts: vec![0; BeatSubdivision::all().len()],
            ticks_sent: 0,
            last_beat: 0.0,
            target_interval: initial_target_interval,
            next_tick_time: 0,
            grid_origin: 0,
            ticks_elapsed: 0,
            start_time: 0,
            last_tick_host_time: 0,
        }
    }
}
