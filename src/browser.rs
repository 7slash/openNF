//! Queries work entirely from the catalog, including for unmounted sources.
use crate::{
    engine::{Catalog, Collection, Item, Library},
    media::Kind,
};
use chrono::{Local, TimeZone};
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
mod search;
mod vocabulary;
pub use items::Items;
use search::Expression;
pub use search::{
    finder_label, parse_duration, search_terms, top_level_terms, unwrap_alternatives,
    valid_comparison,
};
pub use vocabulary::{TagCounts, distinct_tags};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Favorites,
    Recent,
    Copies,
    VerifiedCopies,
    Catalogs(Vec<i64>),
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
    Catalog,
    Tags,
    Label,
    Checksum,
}
impl Sort {
    pub const ALL: [Self; 12] = [
        Self::Name,
        Self::Kind,
        Self::Extension,
        Self::Size,
        Self::Modified,
        Self::Created,
        Self::Rating,
        Self::Path,
        Self::Catalog,
        Self::Tags,
        Self::Label,
        Self::Checksum,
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
            Self::Catalog => "Catalog",
            Self::Tags => "Tags",
            Self::Label => "Label",
            Self::Checksum => "SHA-256",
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
        Expression::parse(&self.search).uses_availability()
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
    pub verified: HashSet<usize>,
    pub hashed: usize,
    names: Vec<String>,
    name_order: OnceLock<(Arc<Vec<usize>>, u64)>,
    recent_since: i64,
    // Rooted by catalog so two identically named folders can coexist across disks.
    children: HashMap<i64, HashMap<PathBuf, Directory>>,
    // Folder item ID -> representative file rows in this snapshot.
    folder_previews: HashMap<i64, Vec<usize>>,
}

#[derive(Default)]
struct Directory {
    // The root has no item. ZIPs can have both an item and virtual children.
    owner: Option<usize>,
    rows: Vec<usize>,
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

/// Evidence from the two most recent catalog snapshots. Two paths can
/// describe the same physical file, even in different catalogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CopyEvidence {
    Reference,
    SameChecksum,
    NameAndSize,
    DifferentChecksum,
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
                .filter(|c| c.is_online())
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

    fn from_items(sources: Vec<Catalog>, mut items: Vec<Item>) -> Self {
        let mut data = CatalogData {
            names: items.iter().map(|item| name(item).to_lowercase()).collect(),
            sources,
            recent_since: Local::now().timestamp() - 30 * 86400,
            ..Default::default()
        };
        let mut seen = HashMap::new();
        let mut checksums = HashMap::new();
        let mut folders = Vec::new();
        let mut counts = vocabulary::Builder::default();
        let mut favorites = 0;
        for (idx, item) in items.iter().enumerate() {
            if item.kind != Kind::Folder
                && item.size != 0
                && !item.archived
                && let Some(first) = seen.insert((data.names[idx].as_str(), item.size), idx)
            {
                data.copies.extend([first, idx]);
            }
            if item.kind != Kind::Folder
                && !item.archived
                && let Some(hash) = item.checksum.as_deref().filter(|hash| !hash.is_empty())
            {
                data.hashed += 1;
                if let Some(first) = checksums.insert((hash, item.size), idx) {
                    data.verified.extend([first, idx]);
                }
            }
            if item.kind == Kind::Folder {
                folders.push(idx);
            }
            let children_by_path = data.children.entry(item.catalog_id).or_default();
            if matches!(item.kind, Kind::Folder | Kind::Archive) {
                children_by_path.entry(item.path.clone()).or_default().owner = Some(idx);
            }
            let parent = item.path.parent().unwrap_or(Path::new(""));
            if let Some(children) = children_by_path.get_mut(parent) {
                children.rows.push(idx);
            } else {
                children_by_path.insert(
                    parent.to_owned(),
                    Directory {
                        owner: None,
                        rows: vec![idx],
                    },
                );
            }
            *data.counts.entry(item.kind).or_default() += 1;
            data.recent += usize::from(item.modified >= data.recent_since);
            favorites += usize::from(item.favorite);
            counts.include(&item.tags);
        }
        // SQLite does not guarantee parent-before-child order. Every descendant
        // has a longer path, so a single bottom-up pass covers deep trees too.
        // Archive files contribute their actual size. Their virtual children
        // contribute only to folder totals within the archive.
        drop(checksums);
        folders.sort_unstable_by_key(|&i| std::cmp::Reverse(items[i].path.as_os_str().len()));
        for idx in folders {
            let folder = &items[idx];
            let children = &data.children[&folder.catalog_id][&folder.path].rows;
            // Pick once while indexing, never walk a large folder during paint.
            // If it only has subfolders, sample one preview from each branch.
            let mut previews: Vec<_> = children
                .iter()
                .copied()
                .filter(|&i| items[i].thumbnail.is_some())
                .take(3)
                .collect();
            if previews.is_empty() {
                previews.extend(
                    children
                        .iter()
                        .filter_map(|&i| data.folder_previews.get(&items[i].id)?.first().copied())
                        .take(3),
                );
            }
            if !previews.is_empty() {
                data.folder_previews.insert(folder.id, previews);
            }
            items[idx].size = children.iter().fold(0u64, |total, &child| {
                total.saturating_add(items[child].size)
            });
        }
        Self {
            data: Arc::new(data),
            items: Items::from(items),
            tags: Arc::new(counts.finish()),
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
            for tag in distinct_tags(&old.tags) {
                counts.remove(tag);
            }
            for tag in distinct_tags(&item.tags) {
                counts.add(tag);
            }
        }
        old.favorite = item.favorite;
        old.rating = item.rating;
        old.tags = item.tags;
        old.note = item.note;
    }

    pub fn source(&self, id: i64) -> Option<&Catalog> {
        // Library::snapshot returns catalogs ordered by ID.
        self.sources
            .binary_search_by_key(&id, |c| c.id)
            .ok()
            .map(|i| &self.sources[i])
    }

    pub fn has_copy_candidates(&self, idx: usize) -> bool {
        self.copies.contains(&idx) || self.verified.contains(&idx)
    }

    /// Include renamed files with identical checksums and explicitly identify
    /// same-name, same-size candidates whose recorded contents differ.
    pub fn compare_copies(
        &self,
        idx: usize,
        canceled: impl Fn() -> bool,
    ) -> Option<Vec<(usize, CopyEvidence)>> {
        let item = &self.items[idx];
        let mut rows = vec![(idx, CopyEvidence::Reference)];
        if !self.has_copy_candidates(idx) {
            return Some(rows);
        }
        let candidates = self.copies.union(&self.verified);
        for (n, &other) in candidates.enumerate() {
            if n.is_multiple_of(256) && canceled() {
                return None;
            }
            let candidate = &self.items[other];
            if idx == other || candidate.size != item.size {
                continue;
            }
            let hashes = item
                .checksum
                .as_deref()
                .zip(candidate.checksum.as_deref())
                .filter(|(a, b)| !a.is_empty() && !b.is_empty());
            let evidence = match hashes {
                Some((a, b)) if a == b => CopyEvidence::SameChecksum,
                _ if item.size == 0 || self.names[idx] != self.names[other] => continue,
                Some(_) => CopyEvidence::DifferentChecksum,
                None => CopyEvidence::NameAndSize,
            };
            rows.push((other, evidence));
        }
        rows.sort_unstable_by_key(|&(i, evidence)| {
            let i = &self.items[i];
            (evidence, i.catalog_id, &i.path)
        });
        Some(rows)
    }
    pub fn contains_folder(&self, id: i64, path: &Path) -> bool {
        self.children
            .get(&id)
            .and_then(|map| map.get(path))
            .is_some_and(|d| {
                !d.rows.is_empty()
                    || d.owner
                        .is_some_and(|row| self.items[row].kind == Kind::Folder)
            })
    }
    /// Lookup stays independent of the number of siblings in the enclosing folder.
    pub fn container_item(&self, id: i64, path: &Path) -> Option<&Item> {
        let d = self.children.get(&id)?.get(path)?;
        let item = &self.items[d.owner?];
        (item.kind == Kind::Folder || !d.rows.is_empty()).then_some(item)
    }
    pub fn children(&self, id: i64, path: &Path) -> &[usize] {
        self.children
            .get(&id)
            .and_then(|map| map.get(path))
            .map_or(&[], |d| d.rows.as_slice())
    }
    pub fn folder_previews(
        &self,
        id: i64,
    ) -> impl Iterator<Item = (&Path, Option<&crate::media::Miniature>)> {
        self.folder_previews
            .get(&id)
            .into_iter()
            .flatten()
            .filter_map(|&i| {
                let item = &self.items[i];
                Some((item.thumbnail.as_deref()?, item.miniature.as_ref()))
            })
    }
    pub fn container(&self, item: &Item) -> bool {
        item.kind == Kind::Folder
            || (item.kind == Kind::Archive
                && !self.children(item.catalog_id, &item.path).is_empty())
    }
    /// Resolve a virtual path using catalog rows only. A ZIP member is not a
    /// filesystem path, and a directory may itself be named like an archive.
    pub fn containing_archive(&self, item: &Item) -> Option<&Item> {
        if !item.archived {
            return None;
        }
        item.path.ancestors().skip(1).find_map(|path| {
            self.container_item(item.catalog_id, path)
                .filter(|parent| !parent.archived && parent.kind == Kind::Archive)
        })
    }

    /// Sum the top-most entries in a selection. A folder includes all its
    /// indexed descendants. A ZIP contributes its stored size, but selecting
    /// only members reports their expanded sizes.
    pub fn total_bytes(
        &self,
        rows: impl Iterator<Item = usize> + Clone,
        cancel: &AtomicBool,
    ) -> Option<u64> {
        let mut parents = HashSet::new();
        let mut bytes = 0u64;
        for (n, idx) in rows.clone().enumerate() {
            if n.is_multiple_of(256) && cancel.load(AtomicOrdering::Relaxed) {
                return None;
            }
            let item = &self.items[idx];
            bytes = bytes.saturating_add(item.size);
            if self.container(item) {
                parents.insert((item.catalog_id, item.path.as_path()));
            }
        }
        if parents.is_empty() {
            return Some(bytes);
        }
        bytes = 0;
        for (n, idx) in rows.enumerate() {
            if n.is_multiple_of(256) && cancel.load(AtomicOrdering::Relaxed) {
                return None;
            }
            let item = &self.items[idx];
            if !item
                .path
                .ancestors()
                .skip(1)
                .any(|p| parents.contains(&(item.catalog_id, p)))
            {
                bytes = bytes.saturating_add(item.size);
            }
        }
        Some(bytes)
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
        self.query_with_folders(location, sort, descending, keep, cancel, None)
    }

    /// Expand only direct folder listings. Recursive views and searches already
    /// list descendants and must never insert the same item twice.
    pub fn query_with_folders(
        &self,
        location: &Location,
        sort: Sort,
        descending: bool,
        keep: Option<i64>,
        cancel: &AtomicBool,
        expanded: Option<&HashSet<i64>>,
    ) -> Option<Matches> {
        if cancel.load(AtomicOrdering::Relaxed) {
            return None;
        }
        let mut terms = Expression::parse(&location.search);
        terms.prepare(self, cancel)?;
        let catalogs = match &location.scope {
            Scope::Catalogs(ids) => ids.iter().copied().collect::<HashSet<_>>(),
            _ => HashSet::new(),
        };
        let tag_key = match &location.scope {
            Scope::Tag(tag) => tag.to_lowercase(),
            _ => String::new(),
        };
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
        if let (Some(roots), Some(expanded)) = (direct, expanded)
            && !expanded.is_empty()
        {
            return self.folder_tree(roots, (sort, descending), keep, cancel, expanded);
        }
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
        let mut may_overlap = false;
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
                Scope::VerifiedCopies => self.verified.contains(&idx),
                Scope::Catalogs(_) => catalogs.contains(&item.catalog_id),
                Scope::Tag(_) => tags(&item.tags).any(|t| {
                    if t.is_ascii() {
                        t.eq_ignore_ascii_case(&tag_key)
                    } else {
                        t.to_lowercase() == tag_key
                    }
                }),
                Scope::Collection(_) => collection.is_some_and(|c| c.members.contains(&item.id)),
                Scope::Kind(kind) => item.kind == *kind,
                Scope::Folder(id, path) => {
                    direct.is_some()
                        || (*id == item.catalog_id
                            && item.path != *path
                            && item.path.starts_with(path))
                }
            };
            if inside && terms.matches(self, idx, &mut scratch) {
                rows.push(idx);
                if keep == Some(item.id) {
                    keep_row = Some(idx);
                }
                if !all || direct.is_some() || (item.kind != Kind::Folder && !item.archived) {
                    bytes = bytes.saturating_add(item.size);
                }
                may_overlap |= matches!(item.kind, Kind::Folder | Kind::Archive);
            }
        }
        // Siblings never overlap. A complete catalog already counts each
        // physical entry once. Only arbitrary subsets need ancestry checks.
        if !all && direct.is_none() && may_overlap {
            bytes = self.total_bytes(rows.iter().copied(), cancel)?;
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

    fn folder_tree(
        &self,
        roots: &[usize],
        (sort, descending): (Sort, bool),
        keep: Option<i64>,
        cancel: &AtomicBool,
        expanded: &HashSet<i64>,
    ) -> Option<Matches> {
        // Pull from the end of the stack. Reverse the comparison so siblings
        // appear in the requested order, regardless of the depth of the tree.
        let compare = |&i: &usize, &j: &usize| self.compare(j, i, sort, descending);
        let mut pending = roots.to_vec();
        sort_cancellable(&mut pending, compare, cancel)?;
        let mut rows = Vec::with_capacity(roots.len());
        let mut selected = 0;
        let bytes = roots
            .iter()
            .fold(0u64, |n, &idx| n.saturating_add(self.items[idx].size));
        while let Some(idx) = pending.pop() {
            if rows.len().is_multiple_of(256) && cancel.load(AtomicOrdering::Relaxed) {
                return None;
            }
            let item = &self.items[idx];
            if keep == Some(item.id) {
                selected = rows.len();
            }
            rows.push(idx);
            if expanded.contains(&item.id) && self.container(item) {
                let start = pending.len();
                pending.extend_from_slice(self.children(item.catalog_id, &item.path));
                sort_cancellable(&mut pending[start..], compare, cancel)?;
            }
        }
        Some(Matches {
            rows: Arc::new(rows),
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
            Sort::Catalog => self
                .source(a.catalog_id)
                .map(|source| &source.name)
                .cmp(&self.source(b.catalog_id).map(|source| &source.name)),
            Sort::Tags => a.tags.cmp(&b.tags),
            Sort::Label => a.finder_color.cmp(&b.finder_color),
            Sort::Checksum => a.checksum.cmp(&b.checksum),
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
            miniature: None,
            details: "MÉTRO".into(),
            rating: 0,
            favorite: false,
            tags: String::new(),
            note: String::new(),
            archived: false,
            checksum: None,
            finder_tags: String::new(),
            finder_color: 0,
            finder_comment: Box::default(),
        }
    }

    #[test]
    fn searches_include_scoped_alternatives_and_specific_metadata() {
        let mut items: Vec<_> = (1..=4).map(example).collect();
        items[0].details = "Camera: Red Sun\nLens: 35 mm\nDimensions: 3600 × 2400\nISO: 640\nCaptured: 2025:07:12 09:00:00".into();
        items[0].created = Local
            .with_ymd_and_hms(2025, 7, 14, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        items[0].finder_tags = "Pink, To Review".into();
        items[0].finder_color = 6;
        items[0].finder_comment = "Client’s café proofs".into();
        items[1].catalog_id = 2;
        items[1].details =
            "Title: Red Sun\nArtist: Earth OR Sky\nDuration: 1:20:03\nYear: 2005".into();
        items[2].catalog_id = 3;
        items[2].details = items[1].details.clone();
        items[3].details = "Author: Red Sun\nKeywords: weather, rain".into();
        let index = Index::from_items(vec![], items);
        let search = |q: &str| {
            index.results(
                &Location {
                    search: q.into(),
                    scope: Scope::Catalogs(vec![1, 2]),
                    ..Default::default()
                },
                Sort::Name,
                false,
            )
        };
        assert_eq!(
            search(r#"camera:"Red Sun" OR title:"Red Sun" year:>=2000"#),
            [0, 1]
        );
        assert_eq!(
            search(r#"(camera:red OR title:red) -artist:"earth OR sky""#),
            [0]
        );
        assert_eq!(
            search(r#"artist:"Earth OR Sky" duration:>=1:20:03 duration:<4804"#),
            [1]
        );
        assert_eq!(search(r#"comment:"Café proofs""#), [0]);
        assert_eq!(search("proofs"), [0]);
        assert!(search("note:proofs").is_empty());
        assert!(search("duration:>4803 OR duration:1:70:00").is_empty());
        assert_eq!(
            search("iso:>=600 width:3600 height:<2500 lens:35 captured:2025-07-12"),
            [0]
        );
        assert!(search("captured:>2025-07-12").is_empty());
        assert_eq!(
            search(r#"label:red finder:"to review" created:<=2025-07-14"#),
            [0]
        );
        assert!(search("label:purple OR created:<2025-07-14").is_empty());
        assert_eq!(search("author:red AND keyword:rain"), [3]);
        assert_eq!(search("author:red OR"), [3]);
        assert!(
            Location {
                search: "name:abc OR (is:offline -ext:png)".into(),
                ..Default::default()
            }
            .uses_availability()
        );
    }

    #[test]
    fn checksum_duplicates_ignore_names_and_unhashed_candidates() {
        let mut items: Vec<_> = (1..=5).map(example).collect();
        items[1].catalog_id = 9;
        items[2].path = items[1].path.clone();
        for &idx in &[0, 1, 3, 4] {
            items[idx].checksum = Some("ab".repeat(32));
        }
        items[3].size = 3;
        items[4].archived = true;
        let index = Index::from_items(vec![], items);
        assert_eq!(index.copies, HashSet::from([1, 2]));
        let mut loc = Location {
            scope: Scope::VerifiedCopies,
            ..Default::default()
        };
        assert_eq!(index.results(&loc, Sort::Checksum, false), [0, 1]);
        loc.scope = Scope::All;
        loc.search = "is:verified is:hashed hash:ABAB".into();
        assert_eq!(index.results(&loc, Sort::Name, false), [0, 1]);
    }

    #[test]
    fn folders_sample_saved_previews_within_their_catalog() {
        let folder = |id, catalog_id, path: &str| Item {
            catalog_id,
            path: path.into(),
            kind: Kind::Folder,
            ..example(id)
        };
        let mut items = vec![
            folder(1, 1, "trip"),
            folder(2, 1, "trip/day"),
            folder(3, 2, "trip/day"),
            Item {
                path: "trip/day/no-preview".into(),
                ..example(4)
            },
        ];
        items.extend((5..=8).map(|id| Item {
            path: format!("trip/day/{id}.jpg").into(),
            thumbnail: Some(format!("{id}.jpg").into()),
            ..example(id)
        }));
        let index = Index::from_items(vec![], items);
        let previews = |id| {
            index
                .folder_previews(id)
                .map(|(p, _)| p)
                .collect::<Vec<_>>()
        };
        assert_eq!(previews(2), ["5.jpg", "6.jpg", "7.jpg"].map(Path::new));
        assert_eq!(previews(1), [Path::new("5.jpg")]);
        assert!(previews(3).is_empty());
        assert!(previews(4).is_empty());
    }

    #[test]
    fn folder_totals_and_expansion_preserve_archive_boundaries_and_sibling_order() {
        let row = |id, path: &str, kind: Kind, size, archived| Item {
            path: path.into(),
            kind,
            size,
            archived,
            ..example(id)
        };
        let items = vec![
            row(1, "a/b/data.jpg", Kind::Image, 5, false),
            row(2, "a", Kind::Folder, 0, false),
            row(3, "a/z.zip", Kind::Archive, 10, false),
            row(4, "a/z.zip/dir", Kind::Folder, 0, true),
            row(5, "a/z.zip/dir/clip", Kind::Video, 500, true),
            row(6, "c", Kind::Folder, 0, false),
            row(7, "a/b", Kind::Folder, 0, false),
        ];
        let index = Index::from_items(vec![], items);
        assert_eq!(index.items[1].size, 15);
        assert_eq!(index.items[3].size, 500);
        assert_eq!(index.items[5].size, 0);
        let loc = Location {
            scope: Scope::Folder(1, PathBuf::new()),
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        let tree = |loc: &Location, opened: &[i64]| {
            index
                .query_with_folders(
                    loc,
                    Sort::Name,
                    false,
                    Some(1),
                    &cancel,
                    Some(&opened.iter().copied().collect()),
                )
                .unwrap()
        };
        let result = tree(&loc, &[2, 7, 3, 4]);
        assert_eq!(*result.rows, [1, 6, 0, 2, 3, 4, 5]);
        assert_eq!(result.selected, 2);
        assert_eq!(*tree(&loc, &[2, 7]).rows, [1, 6, 0, 2, 5]);
        assert_eq!(*tree(&loc, &[7]).rows, [1, 5]);
        assert_eq!(index.results(&loc, Sort::Size, false), [5, 1]);
        let filtered = Location {
            search: "kind:folder size:>=15".into(),
            ..loc
        };
        assert_eq!(*tree(&filtered, &[2, 3, 4, 7]).rows, [1, 3]);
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
    fn review_queries_distinguish_unhashed_unfiled_and_unpreviewed_files() {
        let mut items: Vec<_> = (1..=5).map(example).collect();
        items[0].note = "Needs a caption".into();
        items[0].thumbnail = Some("cached.jpg".into());
        items[0].tags = "Résumé, RÉSUMÉ".into();
        items[1].tags = "résumé".into();
        items[1].checksum = Some("ab".repeat(32));
        items[2].checksum = Some("cd".repeat(32));
        items[3].checksum = Some("ab".repeat(32));
        items[4].kind = Kind::Folder;
        let mut index = Index::from_items(vec![], items);
        index.collections = Arc::new(vec![Collection {
            id: 1,
            name: "Client Review".into(),
            members: HashSet::from([1, 2, 5]),
        }]);
        let search = |query: &str| {
            let mut rows = index.results(
                &Location {
                    search: query.into(),
                    ..Default::default()
                },
                Sort::Name,
                false,
            );
            rows.sort_unstable();
            rows
        };
        assert_eq!(index.tags["RÉSUMÉ"], 2);
        assert_eq!(search("is:note is:preview"), [0]);
        assert_eq!(search("is:unpreviewed"), [1, 2, 3]);
        assert_eq!(search("is:tagged"), [0, 1]);
        assert_eq!(search("is:unmatched"), [2]);
        assert_eq!(search("is:hashed"), [1, 2, 3]);
        assert_eq!(search("is:unfiled"), [2, 3]);
        assert_eq!(search(r#"collection:"client review" -is:preview"#), [1, 4]);
        assert_eq!(
            search(r#"(is:unfiled OR collection:"Client Review") is:tagged"#),
            [0, 1]
        );
        assert!(search("collection:client").is_empty());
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
