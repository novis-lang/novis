//! [`NameSet`]: a set of short names kept in one string.
//!
//! A class's member table lists every method, constant and property name it declares. A set of
//! `String`s makes one allocation per name. A [`NameSet`] keeps the names' text end to end in one
//! `String` and their places in one list sorted by text, so a set makes two allocations however
//! many names it has, and none for a name already in it. A lookup is a binary search.
//!
//! **Cost:** one `(u32, u32)` per name beside its text, in place of a hash set's slot and the
//! name's own allocation. An insert moves the places after it, so a set of `n` names costs
//! `O(n²)` moves to fill; a class declares at most a few hundred members.

/// A set of names in one string, iterated in sorted order. See the [module docs](self).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameSet {
    /// Every name's text, end to end, in the order inserted.
    text: String,
    /// Each name's `start..end` in [`Self::text`], sorted by the name's text.
    places: Vec<(u32, u32)>,
}

impl NameSet {
    /// An empty set, which allocates nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            text: String::new(),
            places: Vec::new(),
        }
    }

    /// Room for `names` more names of `bytes` bytes in all.
    pub fn reserve(&mut self, names: usize, bytes: usize) {
        self.places.reserve(names);
        self.text.reserve(bytes);
    }

    fn name(&self, &(start, end): &(u32, u32)) -> &str {
        &self.text[start as usize..end as usize]
    }

    fn find(&self, name: &str) -> Result<usize, usize> {
        self.places
            .binary_search_by(|place| self.name(place).cmp(name))
    }

    /// Adds `name`, and returns whether it was not in the set yet.
    ///
    /// # Panics
    ///
    /// When the set's text would pass 4 GiB.
    pub fn insert(&mut self, name: &str) -> bool {
        let Err(at) = self.find(name) else {
            return false;
        };
        let start = u32::try_from(self.text.len()).expect("a name set's text fits in 4 GiB");
        self.text.push_str(name);
        let end = u32::try_from(self.text.len()).expect("a name set's text fits in 4 GiB");
        self.places.insert(at, (start, end));
        true
    }

    /// Whether `name` is in the set.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.find(name).is_ok()
    }

    /// The names, in sorted order.
    pub fn iter(&self) -> impl Iterator<Item = &str> + '_ {
        self.places.iter().map(|place| self.name(place))
    }

    /// How many names the set has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.places.len()
    }

    /// Whether the set has no name.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }
}

impl<'a> Extend<&'a str> for NameSet {
    fn extend<I: IntoIterator<Item = &'a str>>(&mut self, names: I) {
        for name in names {
            self.insert(name);
        }
    }
}

impl<'a> FromIterator<&'a str> for NameSet {
    fn from_iter<I: IntoIterator<Item = &'a str>>(names: I) -> Self {
        let mut set = Self::new();
        set.extend(names);
        set
    }
}

#[cfg(test)]
mod tests {
    use super::NameSet;

    #[test]
    fn a_name_set_keeps_each_name_once_in_sorted_order() {
        let mut set = NameSet::new();
        assert!(set.insert("total"));
        assert!(set.insert("add"));
        assert!(!set.insert("total"));
        assert!(set.insert("constructor"));
        assert_eq!(
            set.iter().collect::<Vec<_>>(),
            ["add", "constructor", "total"]
        );
        assert!(set.contains("add"));
        assert!(!set.contains("ad"));
        assert_eq!(set.len(), 3);
    }

    #[test]
    fn a_reserved_name_set_fills_with_no_allocation() {
        let mut set = NameSet::new();
        set.reserve(3, 9);
        let (text, places) = (set.text.capacity(), set.places.capacity());
        set.extend(["abc", "def", "ghi"]);
        assert_eq!((set.text.capacity(), set.places.capacity()), (text, places));
    }
}
