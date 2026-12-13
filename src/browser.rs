//! Queries work entirely from the catalog, including for unmounted sources.
use crate::{
    engine::{Catalog, Item, Library},
    media::Kind,
};
use chrono::{Local, NaiveDate, TimeZone};
use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Favorites,
    Recent,
    Copies,
    Kind(Kind),
    Tag(String),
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

#[derive(Default, Clone)]
pub struct Index {
    pub sources: Vec<Catalog>,
    pub items: Vec<Item>,
    pub counts: BTreeMap<Kind, usize>,
    pub tags: BTreeMap<String, usize>,
    pub favorites: usize,
    pub recent: usize,
    pub copies: HashSet<usize>,
    pub online: HashSet<i64>,
    names: Vec<String>,
    recent_since: i64,
    // Rooted by catalog so two identically named folders can coexist across disks.
    children: HashMap<i64, HashMap<PathBuf, Vec<usize>>>,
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
        data.online = data
            .sources
            .iter()
            .filter(|c| c.root.is_dir())
            .map(|s| s.id)
            .collect();
        Ok(data)
    }

    /// Load the local database without waiting for removable drives or network shares.
    pub fn snapshot(lib: &Library) -> anyhow::Result<Self> {
        let (sources, items) = lib.snapshot()?;
        let mut data = Self {
            items,
            sources,
            recent_since: Local::now().timestamp() - 30 * 86400,
            ..Self::default()
        };
        let mut seen = HashMap::new();
        for (idx, item) in data.items.iter().enumerate() {
            let key = name(item).to_lowercase();
            if item.kind != Kind::Folder
                && item.size != 0
                && !item.archived
                && let Some(first) = seen.insert((key.clone(), item.size), idx)
            {
                data.copies.extend([first, idx]);
            }
            data.names.push(key);
            data.children
                .entry(item.catalog_id)
                .or_default()
                .entry(item.path.parent().unwrap_or(Path::new("")).to_owned())
                .or_default()
                .push(idx);
            *data.counts.entry(item.kind).or_default() += 1;
            data.recent += usize::from(item.modified >= data.recent_since);
        }
        data.recount();
        Ok(data)
    }

    pub fn recount(&mut self) {
        self.tags.clear();
        self.favorites = 0;
        for item in &self.items {
            self.favorites += usize::from(item.favorite);
            for tag in tags(&item.tags) {
                *self.tags.entry(tag.to_owned()).or_default() += 1;
            }
        }
    }

    pub fn source(&self, id: i64) -> Option<&Catalog> {
        self.sources.iter().find(|c| c.id == id)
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
        let terms = parse(&location.search);
        let mut results = if let Scope::Folder(id, path) = &location.scope
            && terms.is_empty()
            && !location.recursive
        {
            self.children(*id, path).to_vec()
        } else {
            self.items
                .iter()
                .enumerate()
                .filter(|(i, item)| {
                    let inside = match &location.scope {
                        Scope::All => true,
                        Scope::Favorites => item.favorite,
                        Scope::Recent => item.modified >= self.recent_since,
                        Scope::Copies => self.copies.contains(i),
                        Scope::Tag(tag) => tags(&item.tags).any(|t| t == tag),
                        Scope::Kind(kind) => item.kind == *kind,
                        Scope::Folder(id, path) => {
                            *id == item.catalog_id
                                && item.path != *path
                                && item.path.starts_with(path)
                        }
                    };
                    inside && terms.iter().all(|term| self.matches(*i, term))
                })
                .map(|(i, _)| i)
                .collect()
        };
        self.sort(&mut results, sort, descending);
        results
    }
    pub fn sort(&self, results: &mut [usize], sort: Sort, descending: bool) {
        results.sort_unstable_by(|&i, &j| {
            let (a, b) = (&self.items[i], &self.items[j]);
            let order = match sort {
                Sort::Name => Ordering::Equal,
                Sort::Kind => a.kind.label().cmp(b.kind.label()),
                Sort::Extension => ext(a).to_lowercase().cmp(&ext(b).to_lowercase()),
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
        })
    }

    fn matches(&self, idx: usize, term: &Term) -> bool {
        let item = &self.items[idx];
        let value = term.value.as_str();
        let has = |text: &str| text.to_lowercase().contains(value);
        let yes = match term.field.as_str() {
            "name" => self.names[idx].contains(value),
            "kind" => item
                .kind
                .label()
                .eq_ignore_ascii_case(value.trim_end_matches('s')),
            "ext" => ext(item).eq_ignore_ascii_case(value.trim_start_matches('.')),
            "path" => has(&item.path.to_string_lossy()),
            "catalog" => self.source(item.catalog_id).is_some_and(|c| has(&c.name)),
            "tag" => tags(&item.tags).any(|tag| tag.to_lowercase() == value),
            "note" => has(&item.note),
            "rating" => compare(item.rating as u64, value, |v| v.parse().ok()),
            "size" => compare(item.size, value, parse_size),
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

#[derive(Debug)]
struct Term {
    field: String,
    value: String,
    exclude: bool,
    day: Option<i64>,
}
fn parse(raw: &str) -> Vec<Term> {
    let mut quoted = false;
    raw.split(|c: char| {
        if c == '"' {
            quoted = !quoted;
        }
        c.is_whitespace() && !quoted
    })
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
            NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .ok()
                .and_then(|d| d.and_hms_opt(0, 0, 0))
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
        })
    })
    .collect()
}
fn compare(actual: u64, raw: &str, convert: impl Fn(&str) -> Option<u64>) -> bool {
    let value = raw.trim_start_matches(['<', '>', '=']);
    convert(value).is_some_and(|n| match &raw[..raw.len() - value.len()] {
        ">=" => actual >= n,
        ">" => actual > n,
        "<=" => actual <= n,
        "<" => actual < n,
        "=" | "" => actual == n,
        _ => false,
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
        assert!(compare(1_500_000, &t[3].value, parse_size));
        assert!(!compare(1_499_999, &t[3].value, parse_size));
        assert!(!compare(0, "invalid", parse_size));
    }
}
