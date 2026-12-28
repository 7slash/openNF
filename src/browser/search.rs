//! Search expressions are compiled once per query. An OR separates alternatives,
//! each of which requires all its terms. Quoted operators are literal words.
use super::{Index, ext, tags};
use chrono::{Local, NaiveDate, TimeZone};
use std::{
    collections::HashSet,
    sync::atomic::{AtomicBool, Ordering},
};

pub fn finder_label(color: u8) -> &'static str {
    match color {
        1 => "Gray",
        2 => "Green",
        3 => "Purple",
        4 => "Blue",
        5 => "Yellow",
        6 => "Red",
        7 => "Orange",
        _ => "None",
    }
}

#[derive(Default)]
pub(super) struct Expression(Vec<Vec<Predicate>>);

enum Predicate {
    Term(Term),
    Group(Expression),
}

impl Expression {
    pub(super) fn parse(raw: &str) -> Self {
        let mut expression = Self::default();
        let mut parents = Vec::new();
        for (openings, part, closing, _) in grouped_terms(raw) {
            for _ in 0..openings {
                parents.push(std::mem::take(&mut expression));
            }
            match part {
                "OR" => {
                    if expression.0.last().is_some_and(|group| !group.is_empty()) {
                        expression.0.push(Vec::new());
                    }
                }
                "AND" => {}
                _ => {
                    if let Some(term) = Term::parse(part) {
                        expression.push(Predicate::Term(term));
                    }
                }
            }
            for _ in 0..closing {
                expression = expression.finish_group(parents.pop().unwrap());
            }
        }
        while let Some(parent) = parents.pop() {
            expression = expression.finish_group(parent);
        }
        expression.trim();
        expression
    }

    fn push(&mut self, predicate: Predicate) {
        if self.0.is_empty() {
            self.0.push(Vec::new());
        }
        self.0.last_mut().unwrap().push(predicate);
    }

    fn trim(&mut self) {
        if self.0.last().is_some_and(Vec::is_empty) {
            self.0.pop();
        }
    }

    fn finish_group(mut self, mut parent: Self) -> Self {
        self.trim();
        if !self.is_empty() {
            parent.push(Predicate::Group(self));
        }
        parent
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Resolve names once per query. Only an explicit "unfiled" query needs
    /// the union of memberships, and it can be canceled while building it.
    pub(super) fn prepare(&mut self, index: &Index, cancel: &AtomicBool) -> Option<()> {
        for predicate in self.0.iter_mut().flatten() {
            match predicate {
                Predicate::Group(group) => group.prepare(index, cancel)?,
                Predicate::Term(t) if t.field == "collection" => {
                    t.collection = index
                        .collections
                        .iter()
                        .position(|c| c.name.to_lowercase() == t.value);
                }
                Predicate::Term(t) if t.field == "is" && t.value == "unfiled" => {
                    let mut filed = HashSet::new();
                    for (n, id) in index
                        .collections
                        .iter()
                        .flat_map(|c| &c.members)
                        .enumerate()
                    {
                        if n.is_multiple_of(256) && cancel.load(Ordering::Relaxed) {
                            return None;
                        }
                        filed.insert(*id);
                    }
                    t.filed = Some(filed);
                }
                _ => {}
            }
        }
        Some(())
    }

    pub(super) fn uses_availability(&self) -> bool {
        self.0.iter().flatten().any(|p| match p {
            Predicate::Term(t) => {
                t.field == "is" && matches!(t.value.as_str(), "online" | "offline")
            }
            Predicate::Group(g) => g.uses_availability(),
        })
    }

    pub(super) fn matches(&self, index: &Index, idx: usize, scratch: &mut String) -> bool {
        self.is_empty()
            || self.0.iter().any(|group| {
                group.iter().all(|p| match p {
                    Predicate::Term(term) => index.matches(idx, term, scratch),
                    Predicate::Group(g) => g.matches(index, idx, scratch),
                })
            })
    }
}

#[derive(Debug)]
struct Term {
    field: String,
    value: String,
    exclude: bool,
    day: Option<i64>,
    range: Option<std::ops::RangeInclusive<u64>>,
    collection: Option<usize>,
    filed: Option<HashSet<i64>>,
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

// A token may open or close several groups. The final depth is also useful
// to the filter editor, which must leave individual OR branches intact.
fn grouped_terms(raw: &str) -> impl Iterator<Item = (usize, &str, usize, usize)> {
    let mut depth = 0;
    search_terms(raw).map(move |mut part| {
        let mut openings = 0;
        while depth < 32 && part.starts_with('(') {
            part = &part[1..];
            openings += 1;
            depth += 1;
        }
        // Preserve literal parentheses inside filenames and quoted phrases.
        let mut closing = 0;
        if depth > 0 && part.ends_with(')') {
            let prefix = part.trim_end_matches(')');
            let mut literal = 0usize;
            let mut quoted = false;
            for c in prefix.chars() {
                match c {
                    '"' => quoted = !quoted,
                    '(' if !quoted => literal += 1,
                    ')' if !quoted => literal = literal.saturating_sub(1),
                    _ => {}
                }
            }
            if !quoted {
                closing = depth.min((part.len() - prefix.len()).saturating_sub(literal));
                part = &part[..part.len() - closing];
                depth -= closing;
            }
        }
        (openings, part, closing, depth)
    })
}

/// Terms outside parentheses. Only these can be changed independently by
/// filter controls, and only when there is no top-level OR.
pub fn top_level_terms(raw: &str) -> impl Iterator<Item = &str> {
    grouped_terms(raw)
        .filter_map(|(_, text, close, depth)| (depth == 0 && close == 0).then_some(text))
}

/// Undo the outer parentheses added to apply a filter to an entire OR search.
pub fn unwrap_alternatives(raw: &str) -> &str {
    if let Some(inner) = raw.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        let mut terms = grouped_terms(raw).peekable();
        while let Some((_, _, _, depth)) = terms.next() {
            if depth == 0 && terms.peek().is_some() {
                return raw;
            }
        }
        if top_level_terms(inner).any(|part| part == "OR") {
            return inner;
        }
    }
    raw
}

/// Validate numeric and date criteria from the metadata editor with the
/// same parser that will run the query against the catalog.
pub fn valid_comparison(raw: &str) -> bool {
    Term::parse(raw).is_some_and(|t| t.range.is_some())
}

impl Term {
    fn parse(part: &str) -> Option<Self> {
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
                        | "collection"
                        | "tag"
                        | "note"
                        | "rating"
                        | "size"
                        | "before"
                        | "after"
                        | "is"
                        | "finder"
                        | "comment"
                        | "label"
                        | "color"
                        | "hash"
                        | "created"
                        | "modified"
                        | "captured"
                        | "camera"
                        | "make"
                        | "lens"
                        | "iso"
                        | "aperture"
                        | "shutter"
                        | "focal"
                        | "width"
                        | "height"
                        | "dimensions"
                        | "duration"
                        | "codec"
                        | "artist"
                        | "album"
                        | "title"
                        | "author"
                        | "subject"
                        | "keyword"
                        | "keywords"
                        | "genre"
                        | "year"
                        | "bitrate"
                        | "pages"
                        | "excerpt"
                )
            })
            .unwrap_or(("", &part));

        let day = if matches!(field, "before" | "after") {
            parse_day(value)
                .and_then(|d| d.and_hms_opt(0, 0, 0))
                .and_then(|t| Local.from_local_datetime(&t).earliest())
                .map(|d| d.timestamp())
        } else {
            None
        };
        let range = match field {
            "size" => numeric_range(value, parse_size),
            "rating" | "width" | "height" | "iso" | "year" | "bitrate" | "pages" => {
                numeric_range(value, |v| v.parse().ok())
            }
            "duration" => numeric_range(value, parse_duration),
            "created" | "modified" | "captured" => {
                numeric_range(value, |v| parse_day(v).map(day_number))
            }
            _ => None,
        };
        Some(Self {
            field: field.into(),
            value: value.into(),
            exclude,
            day,
            range,
            collection: None,
            filed: None,
        })
    }

    fn contains(&self, number: u64) -> bool {
        self.range.as_ref().is_some_and(|r| r.contains(&number))
    }
}

fn parse_day(value: &str) -> Option<NaiveDate> {
    match value {
        "today" => Some(Local::now().date_naive()),
        "7d" | "30d" | "365d" => {
            let days = value.strip_suffix('d')?.parse::<u64>().ok()?;
            Local::now()
                .date_naive()
                .checked_sub_days(chrono::Days::new(days - 1))
        }
        _ => NaiveDate::parse_from_str(value, "%Y-%m-%d").ok(),
    }
}

fn day_number(day: NaiveDate) -> u64 {
    day.signed_duration_since(NaiveDate::MIN).num_days() as u64
}

// Accept seconds as well as the m:ss or h:mm:ss displayed by the inspector.
pub fn parse_duration(value: &str) -> Option<u64> {
    let mut segments = value.split(':').rev().peekable();
    let mut seconds: u64 = 0;
    for unit in [1u64, 60, 3600] {
        let Some(s) = segments.next() else {
            return Some(seconds);
        };
        let count: u64 = s.parse().ok()?;
        if count >= 60 && segments.peek().is_some() {
            return None;
        }
        seconds = seconds.checked_add(count.checked_mul(unit)?)?;
    }
    segments.next().is_none().then_some(seconds)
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

impl Index {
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
            "collection" => term
                .collection
                .is_some_and(|n| self.collections[n].members.contains(&item.id)),
            "label" | "color" => {
                finder_label(item.finder_color).eq_ignore_ascii_case(value)
                    || (item.finder_color == 1 && value == "grey")
                    || Some(item.finder_color) == value.parse().ok()
            }
            "hash" => {
                !value.is_empty() && item.checksum.as_ref().is_some_and(|h| h.starts_with(value))
            }
            "tag" | "finder" => tags(if term.field == "finder" {
                &item.finder_tags
            } else {
                &item.tags
            })
            .any(|tag| {
                if tag.is_ascii() {
                    tag.eq_ignore_ascii_case(value)
                } else {
                    tag.to_lowercase() == value
                }
            }),
            "note" => has(&item.note),
            "comment" => has(&item.finder_comment),
            "rating" => term.contains(u64::from(item.rating)),
            "size" => term.contains(item.size),
            "created" | "modified" => {
                let timestamp = if term.field == "created" {
                    item.created
                } else {
                    item.modified
                };
                timestamp != 0
                    && Local
                        .timestamp_opt(timestamp, 0)
                        .single()
                        .is_some_and(|time| term.contains(day_number(time.date_naive())))
            }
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
                "tagged" => tags(&item.tags).next().is_some(),
                "note" => !item.note.trim().is_empty(),
                "unfiled" => term
                    .filed
                    .as_ref()
                    .is_some_and(|ids| !ids.contains(&item.id)),
                "preview" => item.thumbnail.is_some(),
                "unpreviewed" => item.kind != super::Kind::Folder && item.thumbnail.is_none(),
                "archived" => item.archived,
                "duplicate" => self.copies.contains(&idx),
                "verified" => self.verified.contains(&idx),
                "hashed" => item.checksum.as_deref().is_some_and(|h| !h.is_empty()),
                "unmatched" => {
                    !item.archived
                        && item.kind != super::Kind::Folder
                        && item.checksum.as_deref().is_some_and(|h| !h.is_empty())
                        && !self.verified.contains(&idx)
                }
                _ => false,
            },
            "" => {
                self.names[idx].contains(value)
                    || has(&item.tags)
                    || has(&item.finder_tags)
                    || (!item.finder_comment.is_empty() && has(&item.finder_comment))
                    || has(&item.note)
                    || has(&item.details)
                    || has(&item.path.to_string_lossy())
            }
            field => item.details.lines().any(|line| {
                let Some((key, text)) = line.split_once(": ") else {
                    return false;
                };
                let expected = match field {
                    "width" | "height" => "Dimensions",
                    "keyword" => "Keywords",
                    "focal" => "Focal length",
                    _ => field,
                };
                if !key.eq_ignore_ascii_case(expected) {
                    return false;
                }
                match field {
                    "width" | "height" => text.split_once('×').is_some_and(|(w, h)| {
                        let n = if field == "width" { w } else { h };
                        n.trim().parse().ok().is_some_and(|n| term.contains(n))
                    }),
                    "duration" => parse_duration(text).is_some_and(|n| term.contains(n)),
                    "captured" => text
                        .get(..10)
                        .and_then(|d| {
                            NaiveDate::parse_from_str(d, "%Y-%m-%d")
                                .or_else(|_| NaiveDate::parse_from_str(d, "%Y:%m:%d"))
                                .ok()
                        })
                        .is_some_and(|d| term.contains(day_number(d))),
                    "iso" | "year" | "bitrate" | "pages" => text
                        .split_whitespace()
                        .next()
                        .and_then(|n| n.parse().ok())
                        .is_some_and(|n| term.contains(n)),
                    _ => has(text),
                }
            }),
        };
        yes != term.exclude
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_fields_and_sizes() {
        let t: Vec<_> = search_terms(r#"tag:"red car" -ext:JPG "Sea Lion" size:>=1.5MB"#)
            .filter_map(Term::parse)
            .collect();
        assert_eq!(t.len(), 4);
        assert_eq!(t[0].value, "red car");
        assert!(t[1].exclude);
        assert_eq!(t[2].value, "sea lion");
        let range = t[3].range.as_ref().unwrap();
        assert!(range.contains(&1_500_000));
        assert!(!range.contains(&1_499_999));
        assert!(numeric_range("invalid", parse_size).is_none());
    }
}
