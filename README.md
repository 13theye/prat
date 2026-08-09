# Prat: a fast, accurate, and thread-safe musical clock for creative coding projects

**Goal**
- To provide a painless way to set up and manage a high-performance clock that plays well with others, so a user can quickly start counting rhythm, and focus on the creative.

---

**Features**
- Simple, high-level interface for managing the clock
- Emits events coinciding with beat subdivisions and clock ticks
- Ableton Link compatible via the [`rusty_link`](https://docs.rs/crate/rusty_link) crate — auto-discovers peers on the local network
- Real-time-priority timekeeping thread
- Cloneable control handle for sending commands across threads without mutable access

**Types**
- `BeatEvent` — beat subdivision(s) occurring on a single clock tick, with associated metadata
- `TickEvent` — a clock tick at a moment in time, with associated metadata
- `BeatSubdivision` — a division of the beat

---

## Installation

Add Prat to your `Cargo.toml`:

```toml
[dependencies]
prat-clock = "0.1"
```

Prat uses the [`log`](https://docs.rs/log) crate for diagnostics. To see log output, add a backend to your application:

```toml
[dependencies]
env_logger = "0.11"
```

```rust
fn main() {
    env_logger::init(); // RUST_LOG=prat=debug cargo run
}
```

---

## Ableton Link

Prat uses [Ableton Link](https://www.ableton.com/en/link/) for tempo synchronization. Link sessions are peer-to-peer and auto-discover other Link-enabled applications on the same local network — no configuration required. When Prat is running, it will automatically sync tempo with any other Link peers (Ableton Live, other Prat instances, or any Link-compatible app).

Start/stop sync is opt-in (see `.enable_start_stop_sync()` below).

---

## Examples

Initialize a `ClockService`:

```rust
let mut clock = ClockService::with()
    .tempo(120.0) // Set tempo to 120bpm
    .quantum(4.0) // Four beats to a bar
    .ppqn(24) // 24 ticks (pulses) per quarter note
    .enable_start_stop_sync() // Start and stop with Ableton Link
    .enable_ticks() // Enable ticks (sub-beat pulses)
    .build();
```

Start the service:

```rust
// After ClockService has been initialized, start the service on its own thread.
clock.start_service().unwrap();
```

Unless joining a pre-existing Ableton Link session, start the clock:

```rust
// Begin counting time.
clock.start_clock().unwrap();
```

Subscribe to beat events on a Tokio broadcast channel:

```rust
// Your client app receives beat messages on this channel.
let mut beat_rx = clock.subscribe_to_beat_events().unwrap();
```

Receive beat events and advance your sequencer on quarter note subdivisions:

```rust
// Advance your sequencer every time we receive a quarter note.
while let Ok(beat_event) = beat_rx.try_recv() {
    if beat_event.subdivisions.contains(&BeatSubdivision::Quarter) {
        your_sequencer.advance();
    }
}
```

Optional: define a callback function and let ClockService process beats. Good for things that you want to happen automatically, every time:

```rust
// Tell ClockService to what function to call on every Quarter note.
clock.set_beat_callback(|beat_event| {
    if beat_event.subdivisions.contains(BeatSubdivision::Quarter) {
        your_osc.quarter_note_pulse.send();
    }
});
```
then, in your app's update loop, include:
```rust
// Have ClockService call that function.
clock.process_beat();
```

### Sharing clock control across threads

`ClockService` requires mutable access for setup, but once running you can share a cloneable `WorkerControlChannel` handle to send commands from other threads:

```rust
let control = clock.worker_control_sender();

thread::spawn(move || {
    control.set_tempo(140.0).unwrap();
    control.stop_clock().unwrap();
});
```

---

## On the name "Prat"

"Pace, Rhythm, And Timing" is a term used by audiophiles to describe a component's perceived ability to enhance the rhythmic elements of recorded music — often described as an ability to make the listener start tapping their toes.

The term is controversial because it is entirely subjective. It has been characterized as a psychoacoustic phenomenon arising from extremely accurate timing with low jitter, producing different perceptual results in the digital and analog domains.

We named this clock module Prat as a tongue-in-cheek homage to the tension between the objective, mathematical foundation of music and the subjective, psychological perception of it.

---

## Feedback
As an audiovisual artist, I initially developed Prat to support a number of performance pieces written in Rust. As I standardized 13th Eye's work to use Prat, I realized that the community might find this useful.

Most of my work is creatively focused and bespoke. As such, I welcome any feedback on how to make this tool more useful and reliable for others. PRs and issues are also welcome.

Contact me at:
prat@13theye.com

---

## Acknowledgements
Prat builds upon the work of [anzbert](https://www.github.com/anzbert), whose [`rusty_link`](https://docs.rs/crate/rusty_link) provides the foundational interface to Ableton Link.

--

## License
Ableton Link is dual licensed under GPLv2+ and a proprietary license.
This means that Prat has to be under GPLv2+ as well.
