use prat_clock::ClockService;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[test]
fn test_clock_service_basic() {
    let mut clock = ClockService::with().tempo(120.0).quantum(4.0).build();

    assert!(clock.link_is_enabled());

    clock
        .start_service()
        .expect("Prat: Failed to start clock service");

    let mut beat_rx = clock.subscribe_to_beat_events().unwrap();

    let beat_count = Arc::new(Mutex::new(0));
    let beat_count_clone = Arc::clone(&beat_count);

    let start_time = std::time::Instant::now();
    clock.start_clock().expect("Prat: Failed to start clock");

    while start_time.elapsed() <= Duration::from_millis(4050) {
        if let Ok(beat_event) = beat_rx.try_recv() {
            let mut count = beat_count_clone.lock().unwrap();
            *count += beat_event.subdivisions.len();
            println!(
                "Beat event:\n   Subdivisions: {:?}\n   Beat: {:.3}, Time at beat: {:.5}, Phase: {:.3}",
                beat_event.subdivisions,
                beat_event.beat,
                beat_event.secs_since_start,
                beat_event.phase
            );
        }
        thread::sleep(Duration::from_millis(1));
    }

    clock
        .stop_service()
        .expect("Prat: Failed to stop clock service");

    let final_count = *beat_count.lock().unwrap();
    println!("Total beat events received: {}", final_count);
    assert!(final_count > 0, "Should have received some beat events");
}
