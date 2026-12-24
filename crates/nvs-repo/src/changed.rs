//! Changed copies of valid bytes, for the tests of a parser that no fuzz target can reach
//! (`rule:testing/a-fuzz-search-gates-nothing`).
//!
//! The `nvs` binary's parsers are in no library, so a test gives each one some thousand changed
//! copies of a valid file. The source is seeded with a number the test writes, so every run on
//! every platform reads the same copies, and a failure comes back on the next run.

/// The values a changed byte takes more often than chance gives them: the ends of the ranges a
/// reader compares with, and the characters text formats are built from.
const TELLING: &[u8] = b"\0\x01\x7f\x80\xff\n\r\t \"'\\/.:,=+-0179[]{}";

/// The most bytes one change removes, repeats or inserts.
const LONGEST: usize = 64;

/// A fixed sequence of changed copies.
#[derive(Debug)]
pub struct Changed {
    state: u64,
}

impl Changed {
    /// The sequence `seed` starts. Two sequences with one seed are equal.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// The next number of the sequence, by splitmix64.
    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// A number below `end`, or 0 where `end` is 0.
    pub fn below(&mut self, end: usize) -> usize {
        let end = u64::try_from(end).expect("a length fits a u64").max(1);
        usize::try_from(self.next() % end).expect("it is below a usize")
    }

    /// One of `choices`.
    ///
    /// # Panics
    ///
    /// Where `choices` is empty.
    pub fn one_of<'a, T>(&mut self, choices: &'a [T]) -> &'a T {
        &choices[self.below(choices.len())]
    }

    /// A copy of `valid` with one to four changes, which is never equal to `valid`.
    pub fn of(&mut self, valid: &[u8]) -> Vec<u8> {
        loop {
            let mut bytes = valid.to_vec();
            for _ in 0..=self.below(4) {
                self.change(&mut bytes);
            }
            if bytes != valid {
                return bytes;
            }
        }
    }

    /// One change: a byte flipped or replaced, a run removed, repeated or inserted, or the end cut.
    fn change(&mut self, bytes: &mut Vec<u8>) {
        let at = self.below(bytes.len());
        let end = bytes.len().min(at + 1 + self.below(LONGEST));
        match self.below(8) {
            0..=1 if !bytes.is_empty() => bytes[at] ^= 1 << self.below(8),
            2..=3 if !bytes.is_empty() => bytes[at] = *self.one_of(TELLING),
            4 => drop(bytes.drain(at..end)),
            5 => {
                let run = bytes[at..end].to_vec();
                let to = self.below(bytes.len() + 1);
                bytes.splice(to..to, run);
            }
            6 => bytes.truncate(at),
            _ => {
                let byte = *self.one_of(TELLING);
                let run = vec![byte; 1 + self.below(LONGEST)];
                bytes.splice(at..at, run);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_gives_the_same_changed_copies_and_none_is_the_original() {
        let (mut one, mut two) = (Changed::new(7), Changed::new(7));
        for valid in [&b"a valid file"[..], b"x", b""] {
            for _ in 0..500 {
                let copy = one.of(valid);
                assert_eq!(copy, two.of(valid));
                assert_ne!(copy, valid);
            }
        }
    }
}
