//! Public types to be utilized by every client application that uses Prat

/// BeatEvents are unique events generated on every beat subdivision.
/// - The `subdivision` and `subdivision_counts` vecs are indexed by `BeatSubdivision` cast into `u8`
#[derive(Debug, Clone)]
pub struct BeatEvent {
    /// the beat subdivisions that occurred
    pub subdivisions: Vec<BeatSubdivision>,
    /// the number of times each subdivision has occurred
    pub subdivision_counts: Vec<u64>,
    /// Link Beat time
    pub beat: f64,
    /// Link Beat phase
    pub phase: f64,
    /// The time since the clock started in seconds
    pub secs_since_start: f64,
}

/// TickEvents are unique events generated on every tick of the clock.
#[derive(Debug, Copy, Clone)]
pub struct TickEvent {
    /// number of ticks since the clock started
    pub tick_count: u64,
    /// host time of this tick, in Link microseconds
    pub tick_host_time: i64,
    /// host time of the next tick, in Link microseconds
    pub next_tick_time: i64,
    /// the time since the clock started in seconds
    pub secs_since_start: f64,
}

/// Individual subdivisions of a beat.
/// Each subdivision can be cast into an integer, which allows for indexing into a vector.
/// - 0: Triplet, 1: Whole, 2: Half, 3: Quarter, 4: Eighth, 5: Sixteenth
#[repr(u8)] // allows for indexing by casting into integer
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BeatSubdivision {
    Whole = 1,
    Half = 2,
    Quarter = 3,
    Eighth = 4,
    Sixteenth = 5,
    Triplet = 0,
}

impl BeatSubdivision {
    /// Return the time division multiplier for the subdivision.
    pub fn multiplier(&self) -> f64 {
        match self {
            BeatSubdivision::Whole => 0.25,
            BeatSubdivision::Half => 0.5,
            BeatSubdivision::Quarter => 1.0,
            BeatSubdivision::Eighth => 2.0,
            BeatSubdivision::Sixteenth => 4.0,
            BeatSubdivision::Triplet => 3.0,
        }
    }

    /// Returns a symbol representing the beat subdivision.
    /// - o: whole
    /// - 1/2: half
    /// - ♩: quarter
    /// - ♪: eighth
    /// - ♬: sixteenth
    /// - ♪.: triplet
    pub fn symbol(&self) -> &'static str {
        match self {
            BeatSubdivision::Whole => "o",
            BeatSubdivision::Half => "1/2",
            BeatSubdivision::Quarter => "♩",
            BeatSubdivision::Eighth => "♪",
            BeatSubdivision::Sixteenth => "♬",
            BeatSubdivision::Triplet => "♪.",
        }
    }

    /// Returns the name of the beat subdivision.
    /// - Whole
    /// - Half
    /// - Quarter
    /// - Eighth
    /// - Sixteenth
    /// - Triplet
    pub fn name(&self) -> &'static str {
        match self {
            BeatSubdivision::Whole => "Whole",
            BeatSubdivision::Half => "Half",
            BeatSubdivision::Quarter => "Quarter",
            BeatSubdivision::Eighth => "Eighth",
            BeatSubdivision::Sixteenth => "Sixteenth",
            BeatSubdivision::Triplet => "Triplet",
        }
    }

    /// Return all beat subdivisions.
    pub fn all() -> &'static [BeatSubdivision] {
        &[
            BeatSubdivision::Whole,
            BeatSubdivision::Half,
            BeatSubdivision::Quarter,
            BeatSubdivision::Eighth,
            BeatSubdivision::Sixteenth,
            BeatSubdivision::Triplet,
        ]
    }
}
