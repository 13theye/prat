//! Run with: RUST_LOG=debug cargo run --example basic_clock
//! to also see ClockService/Worker's internal log messages.

use prat_clock::{BeatEvent, BeatSubdivision, ClockService, TickEvent};
use std::thread;
use std::time::Duration;

// Set to true to demonstrate callback functionality. Tick events won't be shown.
const USE_CALLBACKS: bool = false;

fn main() {
    env_logger::init();

    println!("This example will run a clock at 120 bpm for 8 seconds.");
    println!("Then, it will stop the clock and wait for 5 seconds.");
    println!("The clock will resume for another 8 seconds,");
    println!("change the tempo to 180 bpm on the fly,");
    println!("and then continue for another 8 seconds.");
    println!("It will print all ticks and beat events as they occur.\n\n");

    thread::sleep(Duration::from_secs(1));

    println!("\nStarting ClockService example...\n");

    let mut clock = ClockService::with()
        .tempo(120.0)
        .quantum(4.0)
        .ppqn(24)
        .enable_ticks()
        .build();

    // Demonstrate callback functionality
    if USE_CALLBACKS {
        clock.set_beat_callback(|beat_event| print_beat_event(&beat_event));
    }

    // Start the timing thread
    clock.start_service().unwrap_or_else(|e| {
        eprintln!("Failed to start clock service thread: {}", e);
        std::process::exit(1);
    });

    // Subscribe to beat and tick events
    let mut tick_rx = clock.subscribe_to_ticks().unwrap();
    let mut beat_rx = clock.subscribe_to_beat_events().unwrap();

    // Process beats and ticks for a few seconds
    let _ = clock.start_clock();
    let start_time = std::time::Instant::now();
    while start_time.elapsed() < Duration::from_millis(8010) {
        // Process beat events from the subscription
        if !USE_CALLBACKS {
            // Process tick events from the subscription
            while let Ok(tick_event) = tick_rx.try_recv() {
                print_tick_event(&tick_event);
            }

            // Process beat events from the subscription
            while let Ok(beat_event) = beat_rx.try_recv() {
                print_beat_event(&beat_event);
            }
        } else {
            // Callback-based processing: trigger events from within ClockService
            clock.process_beat();
        }

        thread::sleep(Duration::from_millis(1));
    }

    // Stop the clock
    println!("\n\nStopping clock...");
    clock.stop_clock().unwrap_or_else(|e| {
        eprintln!("Failed to stop the clock: {}", e);
        std::process::exit(1);
    });

    // Wait 5 secs
    println!("Waiting 5 seconds...");
    thread::sleep(Duration::from_secs(5));

    // Start the clock again
    println!("Starting clock again...\n\n");
    clock.start_clock().unwrap_or_else(|e| {
        eprintln!("Failed to restart the clock: {}", e);
        std::process::exit(1);
    });

    let start_time = std::time::Instant::now();
    while start_time.elapsed() < Duration::from_millis(8000) {
        // Process beat events from the subscription
        if !USE_CALLBACKS {
            // Process tick events from the subscription
            while let Ok(tick_event) = tick_rx.try_recv() {
                print_tick_event(&tick_event);
            }

            // Process beat events from the subscription
            while let Ok(beat_event) = beat_rx.try_recv() {
                print_beat_event(&beat_event);
            }
        } else {
            // Callback-based processing: trigger events from within ClockService
            clock.process_beat();
        }

        thread::sleep(Duration::from_millis(1));
    }

    // Change tempo mid-stream
    println!("\n\nChanging tempo to 180 BPM...\n\n");

    if let Err(e) = clock.set_tempo(180.0) {
        eprintln!("Failed to set tempo: {}", e);
    }

    // Run for a few more seconds
    let start_time = std::time::Instant::now();
    while start_time.elapsed() < Duration::from_millis(8010) {
        // Continue processing beat events
        while let Ok(beat_event) = beat_rx.try_recv() {
            print_beat_event(&beat_event);
        }

        // Process tick events from the subscription
        while let Ok(tick_event) = tick_rx.try_recv() {
            println!(
                "Fast tempo tick #{}: {:.6}s",
                tick_event.tick_count, tick_event.secs_since_start
            );
        }

        thread::sleep(Duration::from_millis(1));
    }

    // Stop the clock service
    clock.stop_service().unwrap_or_else(|e| {
        eprintln!("Failed to stop the worker thread: {}", e);
        std::process::exit(1);
    });

    println!("\n\nExample completed.");
}

fn print_beat_event(beat_event: &BeatEvent) {
    for subdivision in beat_event.subdivisions.iter().copied() {
        match subdivision {
            BeatSubdivision::Quarter => println!(
                "🥁 {} note at beat {:.2}, count: {}, phase {:.2}, time at beat {:.6}",
                subdivision.name(),
                beat_event.beat,
                beat_event.subdivision_counts[subdivision as usize],
                beat_event.phase,
                beat_event.secs_since_start
            ),
            BeatSubdivision::Eighth => println!(
                "🎵 {} note at beat {:.2}, count: {}, phase {:.2}, time at beat {:.6}",
                subdivision.name(),
                beat_event.beat,
                beat_event.subdivision_counts[subdivision as usize],
                beat_event.phase,
                beat_event.secs_since_start
            ),
            BeatSubdivision::Sixteenth => println!(
                "🎶 {} note at beat {:.2}, count: {}, phase {:.2}, time at beat {:.6}",
                subdivision.name(),
                beat_event.beat,
                beat_event.subdivision_counts[subdivision as usize],
                beat_event.phase,
                beat_event.secs_since_start
            ),
            _ => println!(
                "⏱️  {} at beat {:.2}, count: {}, phase {:.2}, time at beat {:.6}",
                subdivision.symbol(),
                beat_event.beat,
                beat_event.subdivision_counts[subdivision as usize],
                beat_event.phase,
                beat_event.secs_since_start
            ),
        }
    }
}

fn print_tick_event(tick_event: &TickEvent) {
    println!(
        "Tick #{}: host: {}, next: {}, elapsed: {:.6}s",
        tick_event.tick_count,
        tick_event.tick_host_time,
        tick_event.next_tick_time,
        tick_event.secs_since_start
    );
}
