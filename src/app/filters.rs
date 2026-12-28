//! The search text is the source of truth. Presets can be bookmarked, edited
//! from the keyboard, and restored by navigation without separate UI state.
use super::*;
use opennf::browser::{top_level_terms, unwrap_alternatives};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Preset {
    term: &'static str,
    label: &'static str,
}

const fn preset(term: &'static str, label: &'static str) -> Preset {
    Preset { term, label }
}

const TYPES: &[Preset] = &[
    preset("kind:image", "Images"),
    preset("kind:video", "Videos"),
    preset("kind:audio", "Audio"),
    preset("kind:document", "Documents"),
    preset("kind:design", "Design"),
    preset("kind:code", "Code"),
    preset("kind:folder", "Folders"),
    preset("kind:archive", "Archives"),
    preset("kind:other", "Other"),
];
const RATING: &[Preset] = &[
    preset("rating:0", "Unrated"),
    preset("rating:>=1", "1+"),
    preset("rating:>=2", "2+"),
    preset("rating:>=3", "3+"),
    preset("rating:>=4", "4+"),
    preset("rating:5", "5"),
];
const MODIFIED: &[Preset] = &[
    preset("after:today", "Today"),
    preset("after:7d", "7 days"),
    preset("after:30d", "30 days"),
    preset("after:365d", "365 days"),
];
const SIZE: &[Preset] = &[
    preset("size:<1MB", "< 1 MB"),
    preset("size:>10MB", "> 10 MB"),
    preset("size:>100MB", "> 100 MB"),
    preset("size:>1GB", "> 1 GB"),
];
const SOURCE: &[Preset] = &[
    preset("is:online", "Online"),
    preset("is:offline", "Offline"),
    preset("is:archived", "In archives"),
];
const FLAGS: &[Preset] = &[
    preset("is:favorite", "Favorites"),
    preset("is:untagged", "Untagged"),
    preset("is:note", "With notes"),
];
const PREVIEWS: &[Preset] = &[
    preset("is:preview", "Has preview"),
    preset("is:unpreviewed", "No preview"),
    preset("is:unfiled", "Unfiled"),
];
const COPIES: &[Preset] = &[
    preset("is:duplicate", "Possible copies"),
    preset("is:verified", "Verified copies"),
    preset("is:unmatched", "No SHA match"),
];
const SUBFOLDERS: Preset = preset("", "Subfolders");

impl Preset {
    fn parse(term: &str) -> Option<Self> {
        if !term.contains(':') || term.starts_with('-') {
            return None;
        }
        [
            TYPES, RATING, MODIFIED, SIZE, SOURCE, FLAGS, PREVIEWS, COPIES,
        ]
        .into_iter()
        .flatten()
        .find(|p| {
            term.eq_ignore_ascii_case(p.term)
                || (p.term.starts_with("kind:")
                    && term
                        .trim_end_matches(['s', 'S'])
                        .eq_ignore_ascii_case(p.term))
        })
        .copied()
    }

    fn group(self) -> &'static str {
        match self.term {
            "is:online" | "is:offline" => "availability",
            "is:duplicate" | "is:verified" | "is:unmatched" => "duplicates",
            "is:preview" | "is:unpreviewed" => "previews",
            term if term.starts_with("is:") => term,
            term => term.split_once(':').map_or(term, |(group, _)| group),
        }
    }

    fn icon(self) -> Option<(&'static str, u32)> {
        if let Some(kind) = self.term.strip_prefix("kind:") {
            let kind = Kind::ALL
                .into_iter()
                .find(|k| k.label().eq_ignore_ascii_case(kind))?;
            let (icon, _, color) = kind_style(kind);
            return Some((icon, color));
        }
        match self.term {
            "is:favorite" => Some(("loved", RED)),
            "is:untagged" => Some(("tag", ACCENT)),
            "is:note" => Some(("edit", ACCENT)),
            "is:unfiled" => Some(("collection", SOFT)),
            "is:preview" => Some(("image", SOFT)),
            "is:duplicate" => Some(("copy", SOFT)),
            "is:verified" => Some(("check", GOOD)),
            "is:archived" => Some(("archive", GOLD)),
            "" => Some(("folder", ACCENT)),
            _ if self.group() == "rating" && self.term != "rating:0" => Some(("rated", GOLD)),
            _ => None,
        }
    }
}

fn active(loc: &Location) -> Vec<Preset> {
    let mut active = Vec::new();
    if loc.recursive && matches!(loc.scope, Scope::Folder(..)) {
        active.push(SUBFOLDERS);
    }
    // A preset inside one alternative doesn't apply to the entire result.
    if top_level_terms(&loc.search).any(|part| part == "OR") {
        return active;
    }
    for p in top_level_terms(&loc.search).filter_map(Preset::parse) {
        if !active.contains(&p) {
            active.push(p);
        }
    }
    active
}

// A second click removes just that preset. Switching options only replaces
// other presets from the same group. Keep custom predicates and quoted phrases.
fn change(loc: &Location, toggle: Option<Preset>) -> Location {
    let mut next = loc.clone();
    if toggle == Some(SUBFOLDERS) {
        next.recursive = !loc.recursive;
        return next;
    }
    if top_level_terms(&loc.search).any(|part| part == "OR") {
        if let Some(p) = toggle {
            next.search = format!("({}) {}", loc.search, p.term);
        } else {
            next.recursive = false;
        }
        return next;
    }
    let remove = toggle.is_some_and(|p| active(loc).contains(&p));
    next.search.clear();
    let raw = loc.search.as_str();
    let mut start = 0;
    for part in top_level_terms(raw) {
        let Some(old) = Preset::parse(part) else {
            continue;
        };
        let discard = match toggle {
            None => true,
            Some(new) if remove => old == new,
            Some(new) => old.group() == new.group(),
        };
        if discard {
            let span = raw.substr_range(part).unwrap();
            let before = &raw[start..span.start];
            next.search
                .push_str(before.strip_suffix(char::is_whitespace).unwrap_or(before));
            start = span.end;
            if next.search.is_empty() && raw[start..].starts_with(' ') {
                start += 1;
            }
        }
    }
    next.search.push_str(&raw[start..]);
    if next.search.trim().is_empty() {
        next.search.clear();
    }
    if let Some(p) = toggle {
        if !remove {
            // Do not append inside an unfinished quoted phrase.
            if loc.search.matches('"').count() % 2 == 1 {
                next.search.insert_str(0, &format!("{} ", p.term));
            } else {
                if !next.search.is_empty() {
                    next.search.push(' ');
                }
                next.search.push_str(p.term);
            }
        }
    } else {
        next.recursive = false;
    }
    if start != 0 && (remove || toggle.is_none()) {
        let inner = unwrap_alternatives(&next.search);
        if inner.len() < next.search.len() {
            next.search = inner.to_owned();
        }
    }
    next
}

fn toggle(
    preset: Option<Preset>,
    cx: &Cx,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |s, _, _, cx| {
        cx.stop_propagation();
        let next = change(&s.loc, preset);
        if next != s.loc {
            s.apply(next, cx);
            cx.notify();
        }
    })
}

fn choices(title: &'static str, options: &[Preset], current: &[Preset], cx: &Cx) -> Div {
    let mut strip = row().w_full().gap(px(5.)).when(!title.is_empty(), |e| {
        e.child(label(title, 12., SOFT).w(px(63.)).flex_none())
    });
    for &p in options {
        let on = current.contains(&p);
        let cell = row()
            .id(p.term)
            .role(Role::CheckBox).aria_label(p.label).aria_toggled(on.into())
            .tab_index(0).focus_visible(|s|s.border_color(rgb(ACCENT)))
            .debug_selector(|| format!("filter-{}", p.term))
            .h(px(26.))
            .flex_1()
            .min_w_0()
            .gap(px(if title == "Rating" { 3. } else { 5. }))
            .when(p.term == "rating:0", |e| e.flex_none().w(px(61.)))
            .when(p.group() == "kind", |e| e.justify_start().pl(px(9.)))
            .when(p.group() != "kind", |e| e.justify_center())
            .rounded(px(5.))
            .cursor_pointer()
            .bg(rgb(if on { 0x304971 } else { 0x34363e }))
            .border_1()
            .border_color(rgb(if on { 0x6d95e8 } else { 0x41434c }))
            .hover(move |s| s.bg(rgb(if on { 0x385786 } else { 0x40434d })))
            .when_some(p.icon(), |e, (key, color)| {
                e.child(glyph(key, if title == "Rating" { 11. } else { 14. }, color))
            })
            .when(p.term == "is:online", |e| e.child(dot(GOOD)))
            .when(p.term == "is:offline", |e| e.child(dot(FAINT)))
            .when(p.term == "is:unmatched", |e| e.tooltip(|_,cx| cx.new(|_|Tip("Files with a recorded SHA-256 and no matching checksum in this library.".into())).into()))
            .when(p.term == "is:unpreviewed", |e| e.tooltip(|_,cx| cx.new(|_|Tip("Files without a saved preview, including unsupported types.".into())).into()))
            .child(label(p.label, 11.7, if on { 0xf0f5ff } else { TEXT }))
            .on_click(toggle(Some(p), cx));
        strip = strip.child(cell);
    }
    strip
}

impl Workspace {
    pub(super) fn filter_count(&self) -> usize {
        active(&self.loc).len()
    }

    pub(super) fn filter_menu(&self, cx: &Cx) -> Div {
        let current = active(&self.loc);
        let matches = match (self.query.is_some(), self.results.len()) {
            (true, _) => "Searching…".into(),
            (_, 1) => "1 result".into(),
            (_, count) => format!("{count} results"),
        };
        let header = row()
            .w_full()
            .gap(px(8.))
            .child(glyph("filter", 17., ACCENT))
            .child(bold("Filters", 15., TEXT))
            .child(
                button("metadata-filter", "Search rule…", "plus", false)
                    .h(px(25.))
                    .tab_index(0)
                    .focus_visible(|s| s.border_color(rgb(ACCENT)))
                    .debug_selector(|| "metadata-filter".into())
                    .on_click(click(Cmd::Metadata, cx)),
            )
            .child(div().flex_1())
            .child(
                row()
                    .id("filter-reset")
                    .role(Role::Button)
                    .aria_label("Clear filters")
                    .debug_selector(|| "filter-reset".into())
                    .h(px(25.))
                    .child(label(
                        "Clear filters",
                        12.,
                        if current.is_empty() { FAINT } else { ACCENT },
                    ))
                    .when(!current.is_empty(), |e| {
                        e.tab_index(0)
                            .focus_visible(|s| s.bg(rgb(ACTIVE)))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.8))
                            .on_click(toggle(None, cx))
                    }),
            );
        let mut panel = col()
            .w(px(398.))
            .p(px(12.))
            .gap(px(6.))
            .bg(rgb(0x292b32))
            .border_1()
            .border_color(rgb(0x474a55))
            .shadow_lg()
            .rounded(px(10.))
            .occlude()
            .child(header)
            .child(bold("File type", 12., SOFT))
            .child(
                col().w_full().gap(px(5.)).children(
                    TYPES
                        .chunks(3)
                        .map(|options| choices("", options, &current, cx)),
                ),
            )
            .child(line());
        for (title, options) in [
            ("Rating", RATING),
            ("Modified", MODIFIED),
            ("Size", SIZE),
            ("Source", SOURCE),
            ("", FLAGS),
            ("", PREVIEWS),
            ("", COPIES),
        ] {
            panel = panel.child(choices(title, options, &current, cx));
        }
        let footer = row()
            .w_full()
            .gap(px(10.))
            .when(self.source().is_some(), |e| {
                if !self.loc.search.trim().is_empty() && !self.loc.recursive {
                    return e.child(label("Subfolders included", 11.5, SOFT));
                }
                e.child(
                    row()
                        .id("filter-subfolders")
                        .role(Role::CheckBox)
                        .aria_label("Include subfolders")
                        .aria_toggled(self.loc.recursive.into())
                        .tab_index(0)
                        .focus_visible(|s| s.bg(rgb(ACTIVE)))
                        .cursor_pointer()
                        .gap(px(6.))
                        .h(px(26.))
                        .child(
                            row()
                                .size(px(15.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(rgb(if self.loc.recursive {
                                    ACCENT
                                } else {
                                    0x595d6a
                                }))
                                .bg(rgb(if self.loc.recursive { BLUE } else { BASE }))
                                .justify_center()
                                .when(self.loc.recursive, |v| v.child(glyph("check", 11., TEXT))),
                        )
                        .child(label("Include subfolders", 11.5, TEXT))
                        .on_click(toggle(Some(SUBFOLDERS), cx)),
                )
            })
            .child(div().flex_1())
            .child(label(matches, 11.5, SOFT))
            .child(
                button("filters-done", "Done", "", true)
                    .tab_index(0)
                    .focus_visible(|s| s.border_color(rgb(ACCENT)))
                    .debug_selector(|| "filters-done".into())
                    .on_click(click(Cmd::Dismiss, cx)),
            );
        panel.child(line()).child(footer)
    }

    pub(super) fn filter_strip(&self, width: f32, cx: &Cx) -> Option<Div> {
        let current = active(&self.loc);
        if current.is_empty() {
            return None;
        }
        let mut strip = row()
            .w_full()
            .flex_none()
            .h(px(35.))
            .px(px(12.))
            .gap(px(6.))
            .overflow_hidden()
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(LINE));
        // Avoid duplicate Clear actions or half-covered chips beside the popover.
        let open = matches!(self.dialog, Some(Dialog::Filter));
        let mut space = width - if open { 460. } else { 85. };
        for (i, &p) in current.iter().enumerate() {
            if space < 44. {
                break;
            }
            let title = if p.group() == "after" {
                format!("Modified · {}", p.label)
            } else {
                p.label.to_owned()
            };
            let width = 40.
                + title.chars().count() as f32 * 6.7
                + if p.icon().is_some() { 17. } else { 0. };
            if width + if i + 1 < current.len() { 44. } else { 0. } > space {
                strip = strip.child(
                    row()
                        .id("filter-overflow")
                        .flex_none()
                        .px(px(7.))
                        .h(px(22.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(BAR)))
                        .child(bold(format!("+{}", current.len() - i), 11.5, ACCENT))
                        .on_click(click(Cmd::Show(Dialog::Filter), cx)),
                );
                break;
            }
            space -= width;
            strip = strip.child(
                row()
                    .id(("filter-chip", i))
                    .debug_selector(|| format!("chip-{}", p.term))
                    .h(px(22.))
                    .flex_none()
                    .gap(px(5.))
                    .px(px(7.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .bg(rgb(ACTIVE))
                    .hover(|s| s.bg(rgb(0x384d73)))
                    .when_some(p.icon(), |e, (key, color)| e.child(glyph(key, 12., color)))
                    .child(label(title, 11.5, 0xd6e4ff))
                    .child(glyph("close", 11., ACCENT))
                    .on_click(toggle(Some(p), cx)),
            );
        }
        if open {
            return Some(strip);
        }
        Some(
            strip.child(div().flex_1()).child(
                row()
                    .id("clear-filter-strip")
                    .h(px(24.))
                    .flex_none()
                    .cursor_pointer()
                    .child(label("Clear", 11.5, ACCENT))
                    .on_click(toggle(None, cx)),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    #[cfg(all(feature = "visual-test", debug_assertions))]
    use super::{Cmd, Dialog, Modifiers, px, size};
    use super::{FLAGS, Location, Preset, RATING, SOURCE, Scope, TYPES, active, change};

    #[test]
    fn filters_apply_to_all_alternatives_and_leave_inner_presets_alone() {
        let original = Location {
            search: r#"kind:image OR (kind:video is:offline name:"First (cut)")"#.into(),
            ..Default::default()
        };
        assert!(active(&original).is_empty());
        let filtered = change(&original, Preset::parse("is:duplicate"));
        assert_eq!(
            filtered.search,
            format!("({}) is:duplicate", original.search)
        );
        let verified = change(&filtered, Preset::parse("is:verified"));
        assert_eq!(active(&verified), [Preset::parse("is:verified").unwrap()]);
        assert_eq!(change(&verified, None), original);
        let grouped = Location {
            search: "(kind:image OR kind:video) (after:7d OR is:favorite)".into(),
            ..Default::default()
        };
        let rated = change(&grouped, Some(RATING[1]));
        assert_eq!(change(&rated, Some(RATING[1])), grouped);
    }

    #[test]
    fn toggles_preserve_quoted_phrases_custom_fields_and_exclusions() {
        let original = Location {
            search:
                r#"café   "red  is:offline boat" tag:"kind:video studio" -is:favorite size:<=3KB"#
                    .into(),
            scope: Scope::Tag("Work".into()),
            ..Default::default()
        };
        let filtered = change(&original, Some(SOURCE[1]));
        let filtered = change(&filtered, Some(TYPES[1]));
        let filtered = change(&filtered, Some(FLAGS[0]));
        assert_eq!(active(&filtered), [SOURCE[1], TYPES[1], FLAGS[0]]);
        assert_eq!(change(&filtered, None), original);
        let unfinished = Location {
            search: r#"name:"open phrase"#.into(),
            ..original
        };
        let with_source = change(&unfinished, Some(SOURCE[0]));
        assert_eq!(active(&with_source), [SOURCE[0]]);
        assert_eq!(change(&with_source, None), unfinished);
    }

    #[test]
    fn replaces_exclusive_presets_and_toggles_independent_options() {
        let folder = Location {
            search: "IS:ONLINE rating:>=3 kind:images is:archived 20".into(),
            scope: Scope::Folder(7, "Album".into()),
            recursive: true,
        };
        let mut loc = change(&folder, Some(SOURCE[1]));
        loc = change(&loc, Some(RATING[4]));
        loc = change(&loc, Some(TYPES[1]));
        loc = change(&loc, Some(FLAGS[1]));
        assert_eq!(
            loc.search,
            "is:archived 20 is:offline rating:>=4 kind:video is:untagged"
        );
        let removed = change(&loc, Some(SOURCE[2]));
        assert_eq!(
            removed.search,
            "20 is:offline rating:>=4 kind:video is:untagged"
        );
        let reset = change(&removed, None);
        assert_eq!(reset.scope, folder.scope);
        assert_eq!(reset.search, "20");
        assert!(!reset.recursive);
    }

    #[cfg(all(feature = "visual-test", debug_assertions))]
    #[gpui::test]
    fn panel_applies_repeatedly_and_chips_can_remove_individual_terms(
        cx: &mut gpui::TestAppContext,
    ) {
        let (_home, view, cx) = crate::app::tests::workspace(cx);
        cx.simulate_resize(size(px(870.), px(560.)));
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            s.command(Cmd::Search(r#"tag:"new files""#.into()), w, cx);
            s.command(Cmd::Show(Dialog::Filter), w, cx);
        });
        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            cx.run_until_parked();
            let bounds = cx.debug_bounds(selector).expect(selector);
            assert!(bounds.bottom() <= px(560.));
            cx.simulate_click(bounds.center(), Modifiers::none());
        };
        click(cx, "filter-kind:image");
        click(cx, "filter-after:7d");
        click(cx, "filter-is:untagged");
        view.read_with(cx, |s, _| {
            assert!(matches!(s.dialog, Some(Dialog::Filter)));
            assert_eq!(s.filter_count(), 3);
        });
        click(cx, "filters-done");
        click(cx, "chip-kind:image");
        view.read_with(cx, |s, cx| {
            assert_eq!(s.filter_count(), 2);
            assert_eq!(
                s.search.read(cx).text(),
                r#"tag:"new files" after:7d is:untagged"#
            );
        });
        view.update_in(cx, |s, w, cx| s.command(Cmd::Show(Dialog::Filter), w, cx));
        click(cx, "filter-reset");
        view.read_with(cx, |s, _| assert_eq!(s.loc.search, r#"tag:"new files""#));
    }
}
