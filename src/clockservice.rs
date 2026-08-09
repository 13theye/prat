//! clockservice.rs
//!
//! Ableton Link-based basic clock service with dedicated timing thread
//!
//! Basic Operation:
//!
//! use prat::ClockService;
//!
//! 1. Use create a new ClockService instance using the builder:
//!    let clock = ClockService::with().tempo(120.0).quantum(4.0).build();
//!
//! 2. Start the Ableton Link session by spawning the timing worker:
//!    clock.start_service().unwrap();
//!
//! 3. Start the clock:
//!    clock.start_clock().unwrap();
//!
//! 4. Prat uses Tokio broadcast channels to send timing events.
//!    Subscribe to BeatEvent broadcast to receive:
//!    let beat_rx = clock.subscribe_to_beat_events().unwrap();
//!
use crate::{
    builder::ClockServiceBuilder,
    types::{BeatEvent, TickEvent},
    worker::{Worker, WorkerCommand, WorkerState},
};

use log::{debug, info, trace, warn};
use rusty_link::AblLink;
use std::{
    sync::{atomic::AtomicBool, Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tokio::sync::broadcast;

pub(crate) type BeatCallback = Box<dyn Fn(BeatEvent) + Send + 'static>;

/// The entry point for the Ableton Link-based clock service.
///
/// Starts a dedicated timing thread for high stability and accuracy.
/// The timing thread is responsible for:
/// - Maintaining the timing grid
/// - Sending beat events to the main thread
/// - Sending session state snapshots to the main thread
/// - Handling control commands from the main thread
pub struct ClockService {
    // Link components - shared between threads
    pub(crate) link: Arc<AblLink>,

    // Shared state
    // This is wrapped in an Arc for non-blocking, thread-safe access with
    // changes immediately reflected in the timing thread.
    pub(crate) session_params_shared: Arc<Mutex<SessionParams>>, // Bridge to TimingThreadState parameters
    pub(crate) start_stop_sync_enabled: Arc<AtomicBool>,
    pub(crate) clock_is_running: Arc<AtomicBool>,

    // Configuration
    pub(crate) ppqn: u8,
    pub(crate) is_sending_ticks: bool,
    pub(crate) beat_callback: Option<BeatCallback>,

    // Beat channels
    pub(crate) beat_tx: Option<broadcast::Sender<BeatEvent>>, // a channel to which clients can subscribe to receive beat events
    pub(crate) beat_rx: Option<broadcast::Receiver<BeatEvent>>,
    pub(crate) beat_buffer_size: usize,

    // Tick channels
    pub(crate) tick_tx: Option<broadcast::Sender<TickEvent>>, // a channel to which clients can subscribe to receive tick events
    pub(crate) tick_rx: Option<broadcast::Receiver<TickEvent>>,
    pub(crate) tick_buffer_size: usize,

    // Thread control
    pub(crate) worker_join: Option<JoinHandle<()>>,
    pub(crate) control_tx: Option<broadcast::Sender<WorkerCommand>>,

    // Time epoch anchors for converting between Link host time and Instant
    pub(crate) link_anchor: i64,
    pub(crate) instant_anchor: Instant,
}

#[derive(Debug, Copy, Clone)]
pub(crate) struct SessionParams {
    pub tempo: f64,
    pub quantum: f64,
    pub link_is_playing: bool,
}

/// Offers an interface to send WorkerCommands to the timing thread, without needing a mutable reference to the ClockService.
#[derive(Clone)]
pub struct WorkerHandle {
    control_tx: Option<broadcast::Sender<WorkerCommand>>,
}

impl ClockService {
    /// Builder function to create a new ClockService.
    ///
    /// ## Chainable methods:
    /// - .tempo(f64) -- set initial tempo in bpm. This will be overridden if joining an existing session. Default is 120.0
    /// - .quantum(f64) -- set the number of beats per phase reset. Each Link client can set its own quantum. Default is 4.0
    /// - .ppqn(u8) -- set the pulses per quarter note. Default is 24 (same as MIDI)
    /// - .enable_start_stop_sync() -- enable start/stop sync with other devices. Default is false
    /// - .enable_ticks() -- enable sending tick events to the main thread. Default is false
    /// - .beat_buffer_size(usize) -- set the buffer size for the beat channel. Default is 64
    /// - .tick_buffer_size(usize) -- set the buffer size for the tick channel. Default is 64
    /// - .build() -- build the ClockService
    pub fn with() -> ClockServiceBuilder {
        ClockServiceBuilder::new()
    }

    /// Create a new ClockService with the given `tempo` and `quantum`, and default values for the rest of the parameters.
    pub fn new(tempo: f64, quantum: f64) -> Self {
        Self::with().tempo(tempo).quantum(quantum).build()
    }

    /// Start the clock service worker on a new thread
    pub fn start_service(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let Some(mut timing_thread) = self.init_worker() else {
            return Err("Prat: Failed to create worker thread".into());
        };

        debug!("Starting ClockService with {} ppqn...", self.ppqn);
        if self.worker_join.is_some() {
            return Err("Prat: Clock service worker already running".into());
        }

        let worker_handle = thread::Builder::new()
            .name("clock-timing".to_string())
            .spawn(move || {
                let _rt_handle =
                    audio_thread_priority::promote_current_thread_to_real_time(256, 48000)
                        .map_err(|e| warn!("Worker thread real-time promotion failed: {e}"))
                        .ok();
                info!(
                    "Clock timing worker spawned (real-time: {})",
                    _rt_handle.is_some()
                );
                timing_thread.run()
            })?;

        // Save thread handle for easy access
        self.worker_join = Some(worker_handle);

        // Wait a short time to ensure the thread is running
        thread::sleep(Duration::from_millis(100));

        Ok(())
    }

    /// Initialize and integrate a new worker thread from this ClockService.
    fn init_worker(&mut self) -> Option<Worker> {
        let (beat_tx, beat_rx) = broadcast::channel(self.beat_buffer_size);
        let (tick_tx, tick_rx) = broadcast::channel(self.tick_buffer_size);

        let (control_tx, control_rx) = broadcast::channel(32);

        let worker_init_state = WorkerState::new(
            Arc::clone(&self.link),
            self.session_params_shared.clone(),
            Arc::clone(&self.clock_is_running),
            Arc::clone(&self.start_stop_sync_enabled),
            self.ppqn,
        );

        let timing_thread = Worker {
            ppqn: self.ppqn,
            is_sending_ticks: self.is_sending_ticks,
            state: worker_init_state,
            beat_tx: beat_tx.clone(),
            tick_tx: tick_tx.clone(),
            control_rx,
        };

        // Save channels for easy access
        self.beat_tx = Some(beat_tx);
        self.beat_rx = Some(beat_rx);
        self.tick_tx = Some(tick_tx);
        self.tick_rx = Some(tick_rx);
        self.control_tx = Some(control_tx);

        Some(timing_thread)
    }

    /// Stop the clock service and join the timing worker thread
    pub fn stop_service(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(sender) = &self.control_tx {
            sender.send(WorkerCommand::Shutdown)?;
        }

        if let Some(thread) = self.worker_join.take() {
            thread
                .join()
                .map_err(|_| "Prat: Failed to join timing thread")?;
        }

        self.control_tx = None;
        self.beat_tx = None;

        Ok(())
    }

    /// Set the tempo of the Link session.
    pub fn set_tempo(&self, tempo: f64) -> Result<(), Box<dyn std::error::Error>> {
        self.send_worker_command(WorkerCommand::SetLinkTempo(tempo))
    }

    /// Start the clock and Ableton Link transport (if sync is enabled).
    pub fn start_clock(&self) -> Result<(), Box<dyn std::error::Error>> {
        self.send_worker_command(WorkerCommand::Start)
    }

    /// Stop the clock and Ableton Link transport (if sync is enabled).
    pub fn stop_clock(&self) -> Result<(), Box<dyn std::error::Error>> {
        self.send_worker_command(WorkerCommand::Stop)
    }

    /// Set a callback to be called when a beat event occurs.
    /// Internally, this still uses the beat_rx channel to receive beat events, from the timing worker,
    /// so there is no performance gain.
    /// But if the things you want to do with beat events are simple, this is a quick way to set it up.
    pub fn set_beat_callback<F>(&mut self, callback: F)
    where
        F: Fn(BeatEvent) + Send + 'static,
    {
        self.beat_callback = Some(Box::new(callback));
    }

    /// Used to execute the callback if it exists.
    /// Receives beat events from the timing worker, then calls the callback, passing the beat event.
    pub fn process_beat(&mut self) {
        if let Some(receiver) = &mut self.beat_rx {
            while let Ok(beat_event) = receiver.try_recv() {
                if let Some(ref callback) = self.beat_callback {
                    callback(beat_event);
                }
            }
        }
    }

    /// Send a TimingCommand to the timing worker.
    fn send_worker_command(
        &self,
        command: WorkerCommand,
    ) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(sender) = &self.control_tx {
            sender.send(command)?;
        }
        Ok(())
    }

    /***************** Getters, Setters *****************/

    /// Get a handle to the worker thread that contains the control channel.
    /// Lets you send commands to the timing worker without a mutable reference to ClockService.
    pub fn worker_control_sender(&self) -> WorkerHandle {
        WorkerHandle {
            control_tx: self.control_tx.clone(),
        }
    }

    /// Subscribe to beat events channel.
    /// Returns a receiver that can be used to receive beat events.
    /// The receiver will be empty if the clock service is not running.
    pub fn subscribe_to_beat_events(&self) -> Option<broadcast::Receiver<BeatEvent>> {
        let Some(beat_tx) = &self.beat_tx else {
            return None;
        };
        Some(beat_tx.subscribe())
    }

    /// Subscribe to tick events.
    /// Returns a receiver that can be used to receive tick events.
    /// The receiver will be empty if the clock service is not running.
    pub fn subscribe_to_ticks(&self) -> Option<broadcast::Receiver<TickEvent>> {
        let Some(tick_tx) = &self.tick_tx else {
            return None;
        };
        Some(tick_tx.subscribe())
    }

    /// Get the current quantum.
    pub fn quantum(&self) -> f64 {
        let session_params = self.lock_params();
        session_params.quantum
    }

    /// Get the current tempo.
    pub fn tempo(&self) -> f64 {
        let session_params = self.lock_params();
        session_params.tempo
    }

    /// Get the current link is_playing state.
    pub fn link_is_playing(&self) -> bool {
        let session_params = self.lock_params();
        session_params.link_is_playing
    }

    /// Enable/Disable the Ableton Link
    pub fn set_enable_link(&self, enabled: bool) {
        self.link.enable(enabled);
    }

    /// Returns true if the Ableton Link transport is enabled.
    pub fn link_is_enabled(&self) -> bool {
        self.link.is_enabled()
    }

    /// Returns the number of peers in the Ableton Link session.
    pub fn num_peers(&self) -> u64 {
        self.link.num_peers()
    }

    /// Convert a Link host time (microseconds) to a local `Instant`.
    ///
    /// Link host time and `Instant` share the same monotonic clock but have different epochs.
    /// The offset is captured once at construction and held for the lifetime of the service.
    pub fn link_time_to_instant(&self, link_micros: i64) -> Instant {
        let delta = link_micros - self.link_anchor;
        if delta >= 0 {
            self.instant_anchor + Duration::from_micros(delta as u64)
        } else {
            self.instant_anchor - Duration::from_micros((-delta) as u64)
        }
    }

    /***************** Session state helpers ************************ */

    fn lock_params(&self) -> std::sync::MutexGuard<'_, SessionParams> {
        self.session_params_shared.lock().unwrap_or_else(|e| {
            warn!("Session params was poisoned, attempting recovery: {:?}", e);
            e.into_inner()
        })
    }
}

impl Drop for ClockService {
    /// Ensure that the clock service is stopped when it goes out of scope.
    fn drop(&mut self) {
        trace!("Dropping ClockService...");
        let _ = self.stop_service();
        info!("ClockService stopped");
    }
}

impl WorkerHandle {
    /// Send a WorkerControlCommand to the worker.
    /// This is the internal method used by all public command methods.
    fn send_command(&self, command: WorkerCommand) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(sender) = &self.control_tx {
            sender.send(command)?;
        }
        Ok(())
    }

    /// Start clock. Also starts transport if sync is enabled.
    pub fn start_clock(&self) -> Result<(), Box<dyn std::error::Error>> {
        self.send_command(WorkerCommand::Start)
    }

    /// Stop clock. Also stops transport if sync is enabled.
    pub fn stop_clock(&self) -> Result<(), Box<dyn std::error::Error>> {
        self.send_command(WorkerCommand::Stop)
    }

    /// Change the tempo of the Link session. This will set the tempo for everyone in the session.
    pub fn set_tempo(&self, tempo: f64) -> Result<(), Box<dyn std::error::Error>> {
        self.send_command(WorkerCommand::SetLinkTempo(tempo))
    }

    /// Set the quantum.
    pub fn set_quantum(&self, quantum: f64) -> Result<(), Box<dyn std::error::Error>> {
        self.send_command(WorkerCommand::SetQuantum(quantum))
    }
}
