//! Short, insertion-ordered lists in instruction effects. Most nonempty
//! lists contain one item. Keep the singleton inline and grow on demand.

use std::{fmt, ops::Deref, slice};

#[derive(Clone)]
pub(in crate::mir6502) enum EffectList<T> {
    Empty,
    One(T),
    Many(Vec<T>),
}

impl<T> Default for EffectList<T> {
    fn default() -> Self {
        #[cfg(test)]
        if VECTOR_ONLY.get() {
            return Self::Many(Vec::new());
        }
        Self::Empty
    }
}

impl<T> EffectList<T> {
    pub(super) fn push(&mut self, value: T) {
        match self {
            Self::Empty => *self = Self::One(value),
            Self::One(_) => {
                let Self::One(first) = std::mem::take(self) else {
                    unreachable!()
                };
                *self = Self::Many(vec![first, value]);
            }
            Self::Many(values) => values.push(value),
        }
    }

    pub(in crate::mir6502) fn as_slice(&self) -> &[T] {
        match self {
            Self::Empty => &[],
            Self::One(value) => slice::from_ref(value),
            Self::Many(values) => values,
        }
    }
}

impl<T> Deref for EffectList<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T: fmt::Debug> fmt::Debug for EffectList<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_slice().fmt(f)
    }
}

impl<T: PartialEq> PartialEq for EffectList<T> {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<T: Eq> Eq for EffectList<T> {}

impl<T> Extend<T> for EffectList<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, values: I) {
        for value in values {
            self.push(value);
        }
    }
}

impl<'a, T> IntoIterator for &'a EffectList<T> {
    type Item = &'a T;
    type IntoIter = slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<T> IntoIterator for EffectList<T> {
    type Item = T;
    type IntoIter = std::iter::Chain<std::option::IntoIter<T>, std::vec::IntoIter<T>>;

    fn into_iter(self) -> Self::IntoIter {
        let (one, rest) = match self {
            Self::Empty => (None, Vec::new()),
            Self::One(value) => (Some(value), Vec::new()),
            Self::Many(values) => (None, values),
        };
        one.into_iter().chain(rest)
    }
}

#[cfg(test)]
thread_local! {
    static VECTOR_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(super) fn using_vectors<T>(f: impl FnOnce() -> T) -> T {
    let previous = VECTOR_ONLY.replace(true);
    let result = f();
    VECTOR_ONLY.set(previous);
    result
}
