//! The sidebar, the tag editor and tag: queries use the same case-insensitive
//! keys. Keep spelling variants so Undo and removing the last use of a spelling
//! immediately restore the right display name.
use super::{Index, tags};
use std::collections::{BTreeMap, HashSet};

pub fn distinct_tags(text: &str) -> impl Iterator<Item = &str> {
    let mut seen = HashSet::new();
    tags(text).filter(move |tag| seen.insert(tag.to_lowercase()))
}

#[derive(Default, Clone)]
struct Usage {
    spellings: Vec<(String, usize)>,
    count: usize,
}

impl Usage {
    fn include(&mut self, name: &str) {
        match self
            .spellings
            .binary_search_by(|(s, _)| s.as_str().cmp(name))
        {
            Ok(i) => self.spellings[i].1 += 1,
            Err(i) => self.spellings.insert(i, (name.into(), 1)),
        }
        self.count += 1;
    }

    fn display(&self) -> (&str, usize) {
        let spelling = self.spellings.iter().max_by_key(|(_, n)| n).unwrap();
        (&spelling.0, self.count)
    }
}

#[derive(Default)]
pub(super) struct Builder(BTreeMap<String, Usage>);

impl Builder {
    pub(super) fn include(&mut self, text: &str) {
        for tag in distinct_tags(text) {
            self.0.entry(tag.to_lowercase()).or_default().include(tag);
        }
    }
    pub(super) fn finish(self) -> TagCounts {
        TagCounts(self.0.into_iter().collect())
    }
}

/// Sorted keys allow direct access to just the visible rows of the sidebar.
#[derive(Default, Clone)]
pub struct TagCounts(Vec<(String, Usage)>);

impl TagCounts {
    fn find(&self, key: &str) -> Result<usize, usize> {
        self.0.binary_search_by(|(tag, _)| tag.as_str().cmp(key))
    }

    pub fn get(&self, name: &str) -> Option<(&str, usize)> {
        let i = self.find(&name.to_lowercase()).ok()?;
        Some(self.0[i].1.display())
    }

    pub fn starting_with(&self, prefix: &str) -> impl Iterator<Item = (&str, usize)> {
        let key = prefix.to_lowercase();
        let start = self.0.partition_point(|(tag, _)| tag < &key);
        self.0[start..]
            .iter()
            .take_while(move |(tag, _)| tag.starts_with(&key))
            .map(|(_, usage)| usage.display())
    }

    pub(super) fn add(&mut self, tag: &str) {
        let key = tag.to_lowercase();
        let i = self.find(&key).unwrap_or_else(|i| {
            self.0.insert(i, (key, Usage::default()));
            i
        });
        self.0[i].1.include(tag);
    }

    pub(super) fn remove(&mut self, tag: &str) {
        if let Ok(i) = self.find(&tag.to_lowercase()) {
            let usage = &mut self.0[i].1;
            if usage.count == 1 {
                self.0.remove(i);
            } else if let Some(n) = usage.spellings.iter().position(|(s, _)| s == tag) {
                usage.spellings[n].1 -= 1;
                if usage.spellings[n].1 == 0 {
                    usage.spellings.remove(n);
                }
                usage.count -= 1;
            }
        }
    }
}

impl std::ops::Index<&str> for TagCounts {
    type Output = usize;
    fn index(&self, tag: &str) -> &usize {
        &self.0[self.find(&tag.to_lowercase()).expect("unknown tag")]
            .1
            .count
    }
}

impl Index {
    pub fn tag_at(&self, idx: usize) -> Option<(&str, usize)> {
        self.tags.0.get(idx).map(|(_, usage)| usage.display())
    }

    pub fn tag_count(&self) -> usize {
        self.tags.0.len()
    }
}
