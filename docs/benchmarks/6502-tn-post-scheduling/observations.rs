// Added to the scratch timer. Only the untimed census keeps MIR copies.
fn program_id(state: &mut Profile, program: &MirProgram) -> usize {
    state
        .programs
        .iter()
        .rposition(|old| old == program)
        .unwrap_or_else(|| {
            state.programs.push(program.clone());
            state.programs.len() - 1
        })
}

pub struct Event(Instant);

pub fn observe(key: String, program: &MirProgram, refs: &[&MirProgram]) -> Event {
    DATA.with_borrow_mut(|s| {
        let compare = COMPARE.with(|x| *x);
        let id = compare.then(|| program_id(s, program));
        let references = if compare {
            refs.iter().map(|r| program_id(s, r)).collect()
        } else {
            Vec::new()
        };
        let path: Vec<_> = s.stack.iter().map(|e| e.0).collect();
        s.active.push(s.calls.len());
        s.calls.push((key, id, references, path.join(">"), 0, 0));
    });
    Event(Instant::now())
}

impl Drop for Event {
    fn drop(&mut self) {
        let ns = self.0.elapsed().as_nanos();
        DATA.with_borrow_mut(|s| {
            let i = s.active.pop().unwrap();
            s.calls[i].4 = ns;
            if let Some(&parent) = s.active.last() {
                s.calls[parent].5 += ns;
            }
        });
    }
}

#[derive(Default, Debug)]
pub struct Field {
    name: &'static str,
    elapsed: u128,
    used: std::cell::Cell<bool>,
}

impl Field {
    pub fn measure<T>(&mut self, name: &'static str, make: impl FnOnce() -> T) -> T {
        self.name = name;
        let begin = Instant::now();
        let value = make();
        self.elapsed = begin.elapsed().as_nanos();
        value
    }

    pub fn read(&self) {
        self.used.set(true);
    }
}

impl Drop for Field {
    fn drop(&mut self) {
        DATA.with_borrow_mut(|s| {
            let row = s.fields.entry(self.name).or_default();
            row[0] += 1;
            row[1] += self.elapsed;
            if !self.used.get() {
                row[2] += 1;
                row[3] += self.elapsed;
            }
        });
    }
}
