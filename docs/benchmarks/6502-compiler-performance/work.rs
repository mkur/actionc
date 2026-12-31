use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

static COUNTS: [AtomicUsize; KEYS.len()] = [const { AtomicUsize::new(0) }; KEYS.len()];
static LENGTHS: [[[AtomicUsize; 5]; 6]; 3] =
    [const { [const { [const { AtomicUsize::new(0) }; 5] }; 6] }; 3];
static SIZES: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

pub fn add(slot: usize, n: usize) {
    COUNTS[slot].fetch_add(n, Relaxed);
}

pub fn observe(view: usize, lengths: [usize; 6], summary: usize, memory: usize) {
    SIZES[view].store(summary, Relaxed);
    SIZES[3].store(memory, Relaxed);
    for (bins, n) in LENGTHS[view].iter().zip(lengths) {
        bins[n.min(3)].fetch_add(1, Relaxed);
        if n > bins[4].load(Relaxed) {
            bins[4].fetch_max(n, Relaxed);
        }
    }
}

pub fn report() {
    let counts = KEYS
        .iter()
        .zip(COUNTS.iter())
        .map(|(&key, n)| (key, n.load(Relaxed)))
        .collect::<std::collections::BTreeMap<_, _>>();
    let lengths = LENGTHS.each_ref().map(|view| {
        view.each_ref()
            .map(|bins| bins.each_ref().map(|n| n.load(Relaxed)))
    });
    let sizes = SIZES.each_ref().map(|n| n.load(Relaxed));
    println!(
        "{}",
        serde_json::json!({"counts":counts, "lengths":lengths, "sizes":sizes})
    );
}
