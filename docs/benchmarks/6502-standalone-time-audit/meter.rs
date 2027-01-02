//! Only linked into the disposable audit build. Record a tree on the CLI
//! worker. Allocate its buffer before timing and write it after the root.
use std::{
    cell::RefCell,
    io::{BufWriter, Write},
    sync::OnceLock,
    time::Instant,
};

pub static ALLOCATIONS: OnceLock<fn() -> usize> = OnceLock::new();

fn requests() -> usize {
    ALLOCATIONS.get().map_or(0, |read| read())
}

struct Row {
    parent: Option<usize>,
    label: &'static str,
    nanos: u128,
    requests: usize,
}

thread_local! {
    static RECORD: RefCell<(Option<usize>, Vec<Row>)> =
        RefCell::new((None, Vec::with_capacity(65_536)));
}

pub struct Guard(usize, Instant, usize);

pub fn enter(label: &'static str) -> Guard {
    RECORD.with_borrow_mut(|(current, rows)| {
        assert!(rows.len() < rows.capacity());
        let index = rows.len();
        rows.push(Row {
            parent: current.replace(index),
            label,
            nanos: 0,
            requests: 0,
        });
        Guard(index, Instant::now(), requests())
    })
}

impl Drop for Guard {
    fn drop(&mut self) {
        let nanos = self.1.elapsed().as_nanos();
        let delta = requests() - self.2;
        RECORD.with_borrow_mut(|(current, rows)| {
            assert_eq!(current.take(), Some(self.0));
            let row = &mut rows[self.0];
            row.nanos = nanos;
            row.requests = delta;
            *current = row.parent;
            if current.is_none() {
                let mut out = BufWriter::new(std::io::stdout().lock());
                for row in rows {
                    let parent = row.parent.map_or(-1, |i| i as i32);
                    writeln!(out, "{parent},{},{},{}", row.label, row.nanos, row.requests).unwrap();
                }
            }
        });
    }
}
