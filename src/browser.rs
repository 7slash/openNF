//! Queries work entirely from the catalog, including for unmounted sources.
use crate::{
    engine::{Catalog, Collection, Item, Library},
    media::Kind,
};
use chrono::{Local, NaiveDate, TimeZone};
use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering as AtomicOrdering},
    },
};

mod items;
pub use items::Items;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Favorites,
    Recent,
    Copies,
    Kind(Kind),
    Tag(String),
    Collection(i64),
    Folder(i64, PathBuf),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Name,
    Kind,
    Extension,
    Size,
    Modified,
    Created,
    Rating,
    Path,
}
impl Sort {
    pub const ALL: [Self; 8] = [
        Self::Name,
        Self::Kind,
        Self::Extension,
        Self::Size,
        Self::Modified,
        Self::Created,
        Self::Rating,
        Self::Path,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Kind => "Kind",
            Self::Extension => "Extension",
            Self::Size => "Size",
            Self::Modified => "Modified",
            Self::Created => "Created",
            Self::Rating => "Rating",
            Self::Path => "Path",
        }
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub scope: Scope,
    pub search: String,
    pub recursive: bool,
}
impl Location {
    pub fn uses_availability(&self) -> bool {
        parse(&self.search)
            .iter()
            .any(|term| term.field == "is" && matches!(term.value.as_str(), "online" | "offline"))
    }
}

/// The UI, searches and exports may each hold a different version of the
/// annotations and drive status while sharing the same catalog data.
#[derive(Default, Clone)]
pub struct Index {
    data: Arc<CatalogData>,
    pub items: Items,
    pub tags: Arc<TagCounts>,
    pub favorites: usize,
    pub online: Arc<HashSet<i64>>,
    pub collections: Arc<Vec<Collection>>,
}

#[derive(Default)]
pub struct CatalogData {
    pub sources: Vec<Catalog>,
    pub counts: BTreeMap<Kind, usize>,
    pub recent: usize,
    pub copies: HashSet<usize>,
    names: Vec<String>,
    name_order: OnceLock<(Arc<Vec<usize>>, u64)>,
    recent_since: i64,
    // Rooted by catalog so two identically named folders can coexist across disks.
    children: HashMap<i64, HashMap<PathBuf, Vec<usize>>>,
}

impl std::ops::Deref for Index {
    type Target = CatalogData;
    fn deref(&self) -> &CatalogData {
        &self.data
    }
}

pub struct Matches {
    pub rows: Arc<Vec<usize>>,
    pub bytes: u64,
    pub selected: usize,
}

/// Sorted tags support direct access to just the visible rows of the sidebar.
#[derive(Default, Clone)]
pub struct TagCounts(Vec<(String, usize)>);

impl TagCounts {
    fn find(&self, name: &str) -> Result<usize, usize> {
        self.0.binary_search_by(|(tag, _)| tag.as_str().cmp(name))
    }

    fn add(&mut self, tag: &str) {
        match self.find(tag) {
            Ok(idx) => self.0[idx].1 += 1,
            Err(idx) => self.0.insert(idx, (tag.to_owned(), 1)),
        }
    }

    fn remove(&mut self, tag: &str) {
        if let Ok(idx) = self.find(tag) {
            self.0[idx].1 -= 1;
            if self.0[idx].1 == 0 {
                self.0.remove(idx);
            }
        }
    }
}

impl std::ops::Index<&str> for TagCounts {
    type Output = usize;
    fn index(&self, tag: &str) -> &usize {
        &self.0[self.find(tag).expect("unknown tag")].1
    }
}

pub fn name(item: &Item) -> Cow<'_, str> {
    item.path.file_name().unwrap_or_default().to_string_lossy()
}
pub fn ext(item: &Item) -> Cow<'_, str> {
    item.path.extension().unwrap_or_default().to_string_lossy()
}
pub fn tags(text: &str) -> impl Iterator<Item = &str> {
    text.split(',').map(str::trim).filter(|s| !s.is_empty())
}
pub fn byte_size(size: u64) -> String {
    let mut n = size as f64;
    for unit in ["B", "KB", "MB", "GB", "TB", "PB", "EB"] {
        if n < 1000.0 {
            return if unit == "B" || n >= 100. {
                format!("{n:.0} {unit}")
            } else {
                format!("{n:.1} {unit}")
            };
        }
        n /= 1000.0;
    }
    unreachable!()
}
pub fn date(timestamp: i64, time: bool) -> String {
    if timestamp != 0
        && let Some(dt) = Local.timestamp_opt(timestamp, 0).single()
    {
        return dt
            .format(if time {
                "%b %-d, %Y  %H:%M"
            } else {
                "%b %-d, %Y"
            })
            .to_string();
    }
    "—".into()
}

impl Index {
    pub fn load(lib: &Library) -> anyhow::Result<Self> {
        let mut data = Self::snapshot(lib)?;
        data.online = Arc::new(
            data.sources
                .iter()
                .filter(|c| c.root.is_dir())
                .map(|s| s.id)
                .collect(),
        );
        Ok(data)
    }

    /// Load the local database without waiting for removable drives or network shares.
    pub fn snapshot(lib: &Library) -> anyhow::Result<Self> {
        let (sources, items, collections) = lib.snapshot()?;
        let mut index = Self::from_items(sources, items);
        index.collections = Arc::new(collections);
        Ok(index)
    }

    fn from_items(sources: Vec<Catalog>, items: Vec<Item>) -> Self {
        let items = Items::from(items);
        let mut data = CatalogData {
            names: items.iter().map(|item| name(item).to_lowercase()).collect(),
            sources,
            recent_since: Local::now().timestamp() - 30 * 86400,
            ..Default::default()
        };
        let mut seen = HashMap::new();
        let mut counts = BTreeMap::new();
        let mut favorites = 0;
        for (idx, item) in items.iter().enumerate() {
            if item.kind != Kind::Folder
                && item.size != 0
                && !item.archived
                && let Some(first) = seen.insert((data.names[idx].as_str(), item.size), idx)
            {
                data.copies.extend([first, idx]);
            }
            let folders = data.children.entry(item.catalog_id).or_default();
            if item.kind == Kind::Folder {
                folders.entry(item.path.clone()).or_default();
            }
            let parent = item.path.parent().unwrap_or(Path::new(""));
            if let Some(children) = folders.get_mut(parent) {
                children.push(idx);
            } else {
                folders.insert(parent.to_owned(), vec![idx]);
            }
            *data.counts.entry(item.kind).or_default() += 1;
            data.recent += usize::from(item.modified >= data.recent_since);
            favorites += usize::from(item.favorite);
            for tag in tags(&item.tags) {
                *counts.entry(tag.to_owned()).or_default() += 1;
            }
        }
        Self {
            data: Arc::new(data),
            items,
            tags: Arc::new(TagCounts(counts.into_iter().collect())),
            favorites,
            online: Arc::default(),
            collections: Arc::default(),
        }
    }

    /// Apply only the annotation fields, preserving the immutable sort and folder keys.
    pub fn update_annotation(&mut self, idx: usize, item: Item) {
        let old = self.items.get_mut(idx);
        debug_assert_eq!(old.id, item.id);
        self.favorites = self.favorites - usize::from(old.favorite) + usize::from(item.favorite);
        if old.tags != item.tags {
            let counts = Arc::make_mut(&mut self.tags);
            for tag in tags(&old.tags) {
                counts.remove(tag);
            }
            for tag in tags(&item.tags) {
                counts.add(tag);
            }
        }
        old.favorite = item.favorite;
        old.rating = item.rating;
        old.tags = item.tags;
        old.note = item.note;
    }

    pub fn tag_at(&self, idx: usize) -> Option<(&str, usize)> {
        self.tags
            .0
            .get(idx)
            .map(|(name, count)| (name.as_str(), *count))
    }

    pub fn tag_count(&self) -> usize {
        self.tags.0.len()
    }

    pub fn source(&self, id: i64) -> Option<&Catalog> {
        // Library::snapshot returns catalogs ordered by ID.
        self.sources
            .binary_search_by_key(&id, |c| c.id)
            .ok()
            .map(|i| &self.sources[i])
    }
    pub fn contains_folder(&self, id: i64, path: &Path) -> bool {
        self.children
            .get(&id)
            .is_some_and(|map| map.contains_key(path))
    }
    pub fn children(&self, id: i64, path: &Path) -> &[usize] {
        self.children
            .get(&id)
            .and_then(|map| map.get(path))
            .map_or(&[], Vec::as_slice)
    }
    pub fn container(&self, item: &Item) -> bool {
        item.kind == Kind::Folder
            || (item.kind == Kind::Archive
                && !self.children(item.catalog_id, &item.path).is_empty())
    }

    pub fn results(&self, location: &Location, sort: Sort, descending: bool) -> Vec<usize> {
        let matches = self
            .query(location, sort, descending, None, &AtomicBool::new(false))
            .unwrap();
        Arc::unwrap_or_clone(matches.rows)
    }

    pub fn query(
        &self,
        location: &Location,
        sort: Sort,
        descending: bool,
        keep: Option<i64>,
        cancel: &AtomicBool,
    ) -> Option<Matches> {
        if cancel.load(AtomicOrdering::Relaxed) {
            return None;
        }
        let terms = parse(&location.search);
        let collection = if let Scope::Collection(id) = location.scope {
            self.collections.iter().find(|c| c.id == id)
        } else {
            None
        };
        let direct = match &location.scope {
            Scope::Folder(id, path) if terms.is_empty() && !location.recursive => {
                Some(self.children(*id, path))
            }
            _ => None,
        };
        // Keep the default ordering across searches. Only filter it when the
        // task already visits the whole catalog, never for a single folder.
        let entire_catalog = direct.is_none_or(|rows| rows.len() == self.items.len());
        let ordered = if sort == Sort::Name && entire_catalog {
            self.name_order.get()
        } else {
            None
        };
        let all = (matches!(location.scope, Scope::All) && terms.is_empty())
            || (entire_catalog && direct.is_some());
        if all
            && !descending
            && keep.is_none()
            && let Some((rows, bytes)) = ordered
        {
            return Some(Matches {
                rows: rows.clone(),
                bytes: *bytes,
                selected: 0,
            });
        }
        let candidates = ordered.map(|(rows, _)| rows.as_slice()).or(direct);
        let len = candidates.map_or(self.items.len(), <[_]>::len);
        let mut rows = Vec::with_capacity(if all || direct.is_some() { len } else { 0 });
        let mut bytes = 0u64;
        let mut keep_row = None;
        let mut scratch = String::new();
        for pos in 0..len {
            if pos.is_multiple_of(256) && cancel.load(AtomicOrdering::Relaxed) {
                return None;
            }
            let idx = candidates.map_or(pos, |rows| rows[pos]);
            let item = &self.items[idx];
            let inside = match &location.scope {
                Scope::All => true,
                Scope::Favorites => item.favorite,
                Scope::Recent => item.modified >= self.recent_since,
                Scope::Copies => self.copies.contains(&idx),
                Scope::Tag(tag) => tags(&item.tags).any(|t| t == tag),
                Scope::Collection(_) => collection.is_some_and(|c| c.members.contains(&item.id)),
                Scope::Kind(kind) => item.kind == *kind,
                Scope::Folder(id, path) => {
                    direct.is_some()
                        || (*id == item.catalog_id
                            && item.path != *path
                            && item.path.starts_with(path))
                }
            };
            if inside
                && terms
                    .iter()
                    .all(|term| self.matches(idx, term, &mut scratch))
            {
                rows.push(idx);
                if keep == Some(item.id) {
                    keep_row = Some(idx);
                }
                if item.kind != Kind::Folder {
                    bytes = bytes.saturating_add(item.size);
                }
            }
        }
        if ordered.is_some() {
            if descending {
                let split = rows.partition_point(|&idx| self.items[idx].kind == Kind::Folder);
                rows[..split].reverse();
                rows[split..].reverse();
            }
        } else {
            let compare = |&i: &usize, &j: &usize| self.compare(i, j, sort, descending);
            sort_cancellable(&mut rows, compare, cancel)?;
        }
        if cancel.load(AtomicOrdering::Relaxed) {
            return None;
        }
        let selected = keep_row
            .and_then(|idx| rows.iter().position(|&i| i == idx))
            .unwrap_or_default();
        let rows = Arc::new(rows);
        if rows.len() == self.items.len() && sort == Sort::Name && !descending && ordered.is_none()
        {
            let _ = self.name_order.set((rows.clone(), bytes));
        }
        Some(Matches {
            rows,
            bytes,
            selected,
        })
    }

    pub fn sort(&self, results: &mut [usize], sort: Sort, descending: bool) {
        results.sort_unstable_by(|&i, &j| self.compare(i, j, sort, descending));
    }

    fn compare(&self, i: usize, j: usize, sort: Sort, descending: bool) -> Ordering {
        let (a, b) = (&self.items[i], &self.items[j]);
        let order = match sort {
            Sort::Name => Ordering::Equal,
            Sort::Kind => a.kind.label().cmp(b.kind.label()),
            Sort::Extension => extension(&self.names[i]).cmp(extension(&self.names[j])),
            Sort::Size => a.size.cmp(&b.size),
            Sort::Modified => a.modified.cmp(&b.modified),
            Sort::Created => a.created.cmp(&b.created),
            Sort::Rating => a.rating.cmp(&b.rating),
            Sort::Path => a.path.cmp(&b.path),
        }
        .then_with(|| natural(&self.names[i], &self.names[j]))
        .then_with(|| a.path.cmp(&b.path))
        .then_with(|| a.id.cmp(&b.id));
        let order = if descending { order.reverse() } else { order };
        if sort == Sort::Name {
            (b.kind == Kind::Folder)
                .cmp(&(a.kind == Kind::Folder))
                .then(order)
        } else {
            order
        }
    }

    fn matches(&self, idx: usize, term: &Term, scratch: &mut String) -> bool {
        let item = &self.items[idx];
        let value = term.value.as_str();
        let mut has = |text: &str| {
            if text.is_empty() {
                return value.is_empty();
            }
            if !text.is_ascii() {
                return text.to_lowercase().contains(value);
            }
            scratch.clear();
            scratch.push_str(text);
            scratch.make_ascii_lowercase();
            scratch.contains(value)
        };
        let yes = match term.field.as_str() {
            "name" => self.names[idx].contains(value),
            "kind" => item
                .kind
                .label()
                .eq_ignore_ascii_case(value.trim_end_matches('s')),
            "ext" => ext(item).eq_ignore_ascii_case(value.trim_start_matches('.')),
            "path" => has(&item.path.to_string_lossy()),
            "catalog" => self.source(item.catalog_id).is_some_and(|c| has(&c.name)),
            "tag" => tags(&item.tags).any(|tag| {
                if tag.is_ascii() {
                    tag.eq_ignore_ascii_case(value)
                } else {
                    tag.to_lowercase() == value
                }
            }),
            "note" => has(&item.note),
            "rating" => term
                .range
                .as_ref()
                .is_some_and(|r| r.contains(&u64::from(item.rating))),
            "size" => term.range.as_ref().is_some_and(|r| r.contains(&item.size)),
            "before" | "after" => term.day.is_some_and(|t| {
                item.modified != 0
                    && if term.field == "before" {
                        item.modified < t
                    } else {
                        item.modified >= t
                    }
            }),
            "is" => match value {
                "online" => self.online.contains(&item.catalog_id),
                "offline" => !self.online.contains(&item.catalog_id),
                "favorite" => item.favorite,
                "untagged" => tags(&item.tags).next().is_none(),
                "archived" => item.archived,
                "duplicate" => self.copies.contains(&idx),
                _ => false,
            },
            _ => {
                self.names[idx].contains(value)
                    || has(&item.tags)
                    || has(&item.note)
                    || has(&item.details)
                    || has(&item.path.to_string_lossy())
            }
        };
        yes != term.exclude
    }
}

fn extension(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((base, ext)) if !base.is_empty() => ext,
        _ => "",
    }
}

// A running synchronous sort cannot be interrupted by dropping its GPUI task.
// Sort bounded runs and check for cancellation while merging large result sets.
fn sort_cancellable(
    rows: &mut [usize],
    compare: impl Fn(&usize, &usize) -> Ordering,
    cancel: &AtomicBool,
) -> Option<()> {
    const RUN: usize = 8192;
    for chunk in rows.chunks_mut(RUN) {
        if cancel.load(AtomicOrdering::Relaxed) {
            return None;
        }
        chunk.sort_unstable_by(&compare);
    }
    if rows.len() <= RUN {
        return Some(());
    }
    let mut buffer = Vec::with_capacity(rows.len());
    let mut run = RUN;
    while run < rows.len() {
        for pair in rows.chunks_mut(run * 2) {
            if pair.len() <= run {
                continue;
            }
            let (mut left, mut right) = pair.split_at(run);
            buffer.clear();
            while !left.is_empty() && !right.is_empty() {
                if buffer.len().is_multiple_of(1024) && cancel.load(AtomicOrdering::Relaxed) {
                    return None;
                }
                let smaller = if compare(&left[0], &right[0]).is_gt() {
                    &mut right
                } else {
                    &mut left
                };
                buffer.push(smaller[0]);
                *smaller = &smaller[1..];
            }
            buffer.extend_from_slice(left);
            buffer.extend_from_slice(right);
            pair.copy_from_slice(&buffer);
        }
        run *= 2;
    }
    Some(())
}

#[derive(Debug)]
struct Term {
    field: String,
    value: String,
    exclude: bool,
    day: Option<i64>,
    range: Option<std::ops::RangeInclusive<u64>>,
}

/// Preserve quoted phrases and their spelling for editing a saved or live query.
pub fn search_terms(raw: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    raw.split(move |c: char| {
        if c == '"' {
            quoted = !quoted;
        }
        c.is_whitespace() && !quoted
    })
    .filter(|part| !part.is_empty())
}

fn parse(raw: &str) -> Vec<Term> {
    search_terms(raw)
        .filter_map(|part| {
            let exclude = part.starts_with('-') && part.len() > 1;
            let part = part[usize::from(exclude)..].replace('"', "").to_lowercase();
            if part.is_empty() {
                return None;
            }
            let (field, value) = part
                .split_once(':')
                .filter(|(f, _)| {
                    matches!(
                        *f,
                        "name"
                            | "kind"
                            | "ext"
                            | "path"
                            | "catalog"
                            | "tag"
                            | "note"
                            | "rating"
                            | "size"
                            | "before"
                            | "after"
                            | "is"
                    )
                })
                .unwrap_or(("", &part));
            let day = if matches!(field, "before" | "after") {
                let day = match value {
                    "today" => Some(Local::now().date_naive()),
                    "7d" | "30d" | "365d" => {
                        // Calendar days including today. Re-evaluate saved searches
                        // in local time so a DST change doesn't shift the cutoff.
                        let days = value.strip_suffix('d')?.parse::<u64>().ok()?;
                        Local::now()
                            .date_naive()
                            .checked_sub_days(chrono::Days::new(days - 1))
                    }
                    _ => NaiveDate::parse_from_str(value, "%Y-%m-%d").ok(),
                };
                day.and_then(|d| d.and_hms_opt(0, 0, 0))
                    .and_then(|t| Local.from_local_datetime(&t).earliest())
                    .map(|d| d.timestamp())
            } else {
                None
            };
            Some(Term {
                field: field.into(),
                value: value.into(),
                exclude,
                day,
                range: match field {
                    "size" => numeric_range(value, parse_size),
                    "rating" => numeric_range(value, |v| v.parse().ok()),
                    _ => None,
                },
            })
        })
        .collect()
}
fn numeric_range(
    raw: &str,
    convert: impl Fn(&str) -> Option<u64>,
) -> Option<std::ops::RangeInclusive<u64>> {
    let value = raw.trim_start_matches(['<', '>', '=']);
    let n = convert(value)?;
    Some(match &raw[..raw.len() - value.len()] {
        ">=" => n..=u64::MAX,
        ">" => n.checked_add(1)?..=u64::MAX,
        "<=" => 0..=n,
        "<" => 0..=n.checked_sub(1)?,
        "=" | "" => n..=n,
        _ => return None,
    })
}
fn parse_size(raw: &str) -> Option<u64> {
    let (num, unit) = raw.split_at(raw.find(|c: char| c.is_alphabetic()).unwrap_or(raw.len()));
    let factor = match unit {
        "b" | "" => 1.,
        "k" | "kb" => 1e3,
        "m" | "mb" => 1e6,
        "g" | "gb" => 1e9,
        "t" | "tb" => 1e12,
        _ => return None,
    };
    let n = num.parse::<f64>().ok()? * factor;
    (n.is_finite() && n >= 0.).then_some(n as u64)
}

// Compare digit runs by significant length so file2 precedes file10 without integer overflow.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while !a.is_empty() && !b.is_empty() {
        if a[0].is_ascii_digit() && b[0].is_ascii_digit() {
            let run = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
            let (aa, bb) = (run(a), run(b));
            let (x, y) = (&a[..aa], &b[..bb]);
            let x = &x[x.iter().take_while(|&&c| c == b'0').count()..];
            let y = &y[y.iter().take_while(|&&c| c == b'0').count()..];
            let ord = x
                .len()
                .cmp(&y.len())
                .then_with(|| x.cmp(y))
                .then(aa.cmp(&bb));
            if !ord.is_eq() {
                return ord;
            }
            (a, b) = (&a[aa..], &b[bb..]);
        } else {
            if a[0] != b[0] {
                return a[0].cmp(&b[0]);
            }
            (a, b) = (&a[1..], &b[1..]);
        }
    }
    a.len().cmp(&b.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_sort() {
        let mut v = [
            "IMG_10",
            "IMG_2",
            "IMG_001",
            "IMG_1",
            "IMG_100000000000000000000000",
        ];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(&v[..4], ["IMG_1", "IMG_001", "IMG_2", "IMG_10"]);
    }
    #[test]
    fn quoted_fields_and_sizes() {
        let t = parse(r#"tag:"red car" -ext:JPG "Sea Lion" size:>=1.5MB"#);
        assert_eq!(t.len(), 4);
        assert_eq!(t[0].value, "red car");
        assert!(t[1].exclude);
        assert_eq!(t[2].value, "sea lion");
        let range = t[3].range.as_ref().unwrap();
        assert!(range.contains(&1_500_000));
        assert!(!range.contains(&1_499_999));
        assert!(numeric_range("invalid", parse_size).is_none());
    }

    fn example(id: i64) -> Item {
        Item {
            id,
            catalog_id: 1,
            path: format!("file{id}.JPG").into(),
            kind: Kind::Image,
            size: 10,
            modified: Local::now().timestamp(),
            created: 0,
            thumbnail: None,
            details: "MÉTRO".into(),
            rating: 0,
            favorite: false,
            tags: String::new(),
            note: String::new(),
            archived: false,
        }
    }

    #[test]
    fn copies_only_the_edited_page_and_maintains_ordered_tag_counts() {
        let mut index = Index::from_items(vec![], (0..513).map(example).collect());
        let mut item = index.items[256].clone();
        item.tags = "zulu, blue".into();
        item.favorite = true;
        index.update_annotation(256, item.clone());
        let reader = index.clone();
        item.tags = "blue, apple".into();
        item.favorite = false;
        index.update_annotation(256, item);
        assert!(std::ptr::eq(&index.items[1], &reader.items[1]));
        assert!(!std::ptr::eq(&index.items[256], &reader.items[256]));
        assert!(std::ptr::eq(&index.items[512], &reader.items[512]));
        assert_eq!(index.tag_at(0), Some(("apple", 1)));
        assert_eq!(index.tag_at(1), Some(("blue", 1)));
        assert_eq!(index.tag_count(), 2);
        assert_eq!(reader.tag_at(1), Some(("zulu", 1)));
        assert_eq!((index.favorites, reader.favorites), (0, 1));
    }

    #[test]
    fn cached_orders_keep_folders_first_and_filter_collections_by_id() {
        let mut items: Vec<_> = [2, 11, 1, 10, 17].into_iter().map(example).collect();
        items[0].kind = Kind::Folder;
        items[2].kind = Kind::Folder;
        items[4].tags = "red".into();
        let mut index = Index::from_items(vec![], items);
        index.collections = Arc::new(vec![Collection {
            id: 5,
            name: "Review".into(),
            members: HashSet::from([11, 2, 17]),
        }]);
        let all = Location::default();
        let stop = AtomicBool::new(false);
        let asc = index.query(&all, Sort::Name, false, None, &stop).unwrap();
        let warm = index.query(&all, Sort::Name, false, None, &stop).unwrap();
        assert!(Arc::ptr_eq(&asc.rows, &warm.rows));
        assert_eq!(asc.bytes, 30);
        assert_eq!(index.results(&all, Sort::Name, true), [0, 2, 4, 1, 3]);
        let loc = Location {
            scope: Scope::Collection(5),
            search: "métro after:7d is:untagged".into(),
            recursive: false,
        };
        let result = index
            .query(&loc, Sort::Name, true, Some(11), &stop)
            .unwrap();
        assert_eq!(*result.rows, [0, 1]);
        assert_eq!(result.bytes, 10);
        assert_eq!(result.selected, 1);
        stop.store(true, AtomicOrdering::Relaxed);
        assert!(index.query(&all, Sort::Name, false, None, &stop).is_none());
    }

    #[test]
    fn cancellable_sort_merges_partial_runs_and_stops_between_them() {
        let mut values = (0..35_002).map(|n| n * 97 % 7919).collect::<Vec<_>>();
        let mut expected = values.clone();
        expected.sort_unstable();
        let stop = AtomicBool::new(false);
        sort_cancellable(&mut values, usize::cmp, &stop).unwrap();
        assert_eq!(values, expected);
        let cancelled = sort_cancellable(
            &mut values,
            |a, b| {
                stop.store(true, AtomicOrdering::Relaxed);
                b.cmp(a)
            },
            &stop,
        );
        assert!(cancelled.is_none());
    }
}
