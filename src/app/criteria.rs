//! A field picker builds ordinary search text. There is only one expression
//! to edit, bookmark or recall, even when mixing metadata and preset filters.
use super::*;
use opennf::browser::{top_level_terms, valid_comparison};

#[derive(Clone, Copy)]
pub(super) struct Criterion {
    group: usize,
    field: usize,
    comparison: usize,
    alternate: bool,
}

type Fields = &'static [(&'static str, &'static str)];
const GROUPS: &[(&str, Fields)] = &[
    (
        "Files",
        &[
            ("name", "Name"),
            ("ext", "Extension"),
            ("path", "Path"),
            ("catalog", "Catalog"),
            ("tag", "Tag"),
            ("note", "Note"),
            ("collection", "Collection"),
            ("rating", "Rating"),
            ("size", "Size"),
            ("modified", "Modified"),
            ("created", "Created"),
            ("hash", "SHA-256"),
        ],
    ),
    (
        "Photos",
        &[
            ("camera", "Camera"),
            ("make", "Maker"),
            ("lens", "Lens"),
            ("captured", "Capture date"),
            ("width", "Width"),
            ("height", "Height"),
            ("iso", "ISO"),
            ("aperture", "Aperture"),
            ("shutter", "Shutter"),
            ("focal", "Focal length"),
            ("dimensions", "Dimensions"),
            ("keyword", "Keyword"),
        ],
    ),
    (
        "Audio & video",
        &[
            ("duration", "Duration"),
            ("codec", "Codec"),
            ("artist", "Artist"),
            ("album", "Album"),
            ("title", "Title"),
            ("genre", "Genre"),
            ("year", "Year"),
            ("bitrate", "Bit rate"),
        ],
    ),
    (
        "Other",
        &[
            ("author", "Author"),
            ("subject", "Subject"),
            ("pages", "Pages"),
            ("excerpt", "Excerpt"),
            ("title", "Title"),
            ("keyword", "Keyword"),
            ("finder", "Finder tag"),
            ("label", "Label color"),
            ("comment", "Finder comment"),
        ],
    ),
];

impl Criterion {
    fn first(group: usize) -> Self {
        Self {
            group,
            field: 0,
            comparison: 0,
            alternate: false,
        }
    }

    fn key(self) -> &'static str {
        GROUPS[self.group].1[self.field].0
    }

    fn choices(self) -> &'static [(&'static str, &'static str)] {
        match self.key() {
            "created" | "modified" | "captured" => {
                &[("", "On"), (">=", "On or after"), ("<=", "On or before")]
            }
            "size" | "rating" | "height" | "width" | "iso" | "duration" | "year" | "pages"
            | "bitrate" => &[("", "Exactly"), (">=", "At least"), ("<=", "At most")],
            "ext" | "tag" | "collection" | "finder" | "label" => &[("", "Is"), ("-", "Is not")],
            "hash" => &[("", "Starts with"), ("-", "Doesn’t start with")],
            _ => &[("", "Contains"), ("-", "Doesn’t contain")],
        }
    }
    fn hint(self) -> &'static str {
        match self.key() {
            "created" | "modified" | "captured" => "Date  ·  YYYY-MM-DD",
            "duration" => "Duration  ·  seconds, M:SS or H:MM:SS",
            "label" => "Color  ·  red, orange, yellow, green, blue, purple, gray or none",
            "width" | "height" => "Pixels",
            "size" => "File or folder size  ·  bytes, KB, MB, GB or TB",
            "ext" => "Extension  ·  for example, jpg",
            "rating" => "Stars  ·  0 to 5",
            "tag" => "Catalog tag",
            "path" => "Part of the path within a catalog",
            "collection" => "Collection name",
            "hash" => "SHA-256  ·  full checksum or leading characters",
            "bitrate" => "Bit rate  ·  kbps",
            _ => "Value",
        }
    }
    fn append(self, raw: &str, input: &str) -> anyhow::Result<String> {
        let value = input.trim();
        anyhow::ensure!(
            !value.is_empty() && !value.contains('"'),
            "Enter a value without quotation marks."
        );
        let key = self.key();
        if key == "rating" {
            anyhow::ensure!(
                value.parse::<u8>().is_ok_and(|r| r <= 5),
                "Enter a whole number from 0 to 5."
            );
        }
        if key == "label" {
            anyhow::ensure!(
                (0..=7).any(|n| opennf::browser::finder_label(n).eq_ignore_ascii_case(value))
                    || value.eq_ignore_ascii_case("grey")
                    || value.parse::<u8>().is_ok_and(|n| n <= 7),
                "Choose a Finder label color or None."
            );
        }
        let cmp = self.choices()[self.comparison].0;
        let term = if self.choices().len() == 3 {
            let value = if key == "size" {
                value.replace(' ', "")
            } else {
                value.to_owned()
            };
            anyhow::ensure!(
                !value.contains(char::is_whitespace) && !value.starts_with(['>', '<', '=']),
                "Use the comparison buttons and enter a single value."
            );
            let term = format!("{key}:{cmp}{value}");
            anyhow::ensure!(
                valid_comparison(&term),
                "Check the date, number or duration and try again."
            );
            term
        } else {
            if key == "hash" {
                anyhow::ensure!(
                    value.len() <= 64 && value.bytes().all(|c| c.is_ascii_hexdigit()),
                    "Use up to 64 hexadecimal characters."
                );
            }
            format!("{cmp}{key}:\"{value}\"")
        };
        let raw = raw.trim();
        Ok(if raw.is_empty() {
            term
        } else if self.alternate {
            format!("{raw} OR {term}")
        } else if top_level_terms(raw).any(|s| s == "OR") {
            format!("({raw}) {term}")
        } else {
            format!("{raw} {term}")
        })
    }
}

fn choice(id: (&'static str, usize), title: &'static str, active: bool) -> Stateful<Div> {
    row()
        .id(id)
        .role(Role::Button)
        .aria_label(title)
        .aria_toggled(active.into())
        .debug_selector(move || format!("criterion-{title}"))
        .h(px(30.))
        .min_w_0()
        .flex_1()
        .rounded(px(5.))
        .justify_center()
        .cursor_pointer()
        .bg(rgb(if active { ACTIVE } else { 0x32343b }))
        .border_1()
        .border_color(rgb(if active { BLUE } else { 0x42444d }))
        .hover(|e| e.bg(rgb(0x3c4658)))
        .child(label(title, 12., if active { ACCENT } else { TEXT }))
}

impl Workspace {
    pub(super) fn criterion(&mut self, old: Option<Dialog>, w: &mut Window, cx: &mut Cx) {
        if let Some(Dialog::Metadata(c)) = old {
            match c.append(&self.loc.search, self.fields[0].read(cx).text()) {
                Ok(search) => self.go(
                    Location {
                        search,
                        ..self.loc.clone()
                    },
                    cx,
                ),
                Err(e) => {
                    self.dialog = old;
                    self.fields[0].focus_handle(cx).focus(w, cx);
                    self.flash(e.to_string(), cx);
                }
            }
        } else {
            let group = if matches!(old, Some(Dialog::Filter)) {
                0
            } else {
                1
            };
            self.dialog = Some(Dialog::Metadata(Criterion::first(group)));
            self.fill_fields(Default::default(), w, cx);
        }
    }

    pub(super) fn criteria_panel(&self, c: Criterion, cx: &Cx) -> Div {
        let mut panel = dialogs::modal("Add a search rule", cx)
            .w(px(538.))
            .gap(px(11.));
        let select = |criterion: Criterion| {
            cx.listener(move |s, _: &ClickEvent, w, cx| {
                s.dialog = Some(Dialog::Metadata(criterion));
                s.fields[0].focus_handle(cx).focus(w, cx);
                cx.notify()
            })
        };
        let groups = row()
            .w_full()
            .gap(px(5.))
            .children(GROUPS.iter().enumerate().map(|(n, (title, _))| {
                choice(("category", n), title, c.group == n).on_click(select(Criterion {
                    alternate: c.alternate,
                    ..Criterion::first(n)
                }))
            }));
        let fields = GROUPS[c.group].1.chunks(4).enumerate().map(|(n, group)| {
            row()
                .gap(px(5.))
                .children(group.iter().enumerate().map(|(j, &(_, title))| {
                    let i = 4 * n + j;
                    choice(("meta", i), title, c.field == i).on_click(select(Criterion {
                        field: i,
                        comparison: 0,
                        ..c
                    }))
                }))
        });
        panel = panel
            .child(groups)
            .child(line())
            .child(col().h(px(100.)).gap(px(5.)).children(fields))
            .child(line())
            .child(
                row()
                    .gap(px(5.))
                    .children(c.choices().iter().enumerate().map(|(i, &(_, title))| {
                        choice(("comparison", i), title, c.comparison == i)
                            .on_click(select(Criterion { comparison: i, ..c }))
                    })),
            )
            .child(dialogs::field(c.hint(), &self.fields[0]));
        let input = self.fields[0].read(cx).text();
        if let Ok(query) = c.append(&self.loc.search, input) {
            panel = panel.child(label(query, 12., ACCENT).text_ellipsis_middle());
        }
        if !self.loc.search.trim().is_empty() {
            panel = panel.child(
                row()
                    .gap(px(8.))
                    .child(label("Combine with current search", 12., SOFT).flex_1())
                    .children(["AND", "OR"].into_iter().enumerate().map(|(i, title)| {
                        choice(("join", i), title, c.alternate == (i == 1))
                            .max_w(px(60.))
                            .on_click(select(Criterion {
                                alternate: i == 1,
                                ..c
                            }))
                    })),
            );
        }
        panel.child(dialogs::actions("Apply filter", Cmd::Metadata, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{Criterion, GROUPS};

    fn rule(key: &str, comparison: usize) -> Criterion {
        let mut c = Criterion::first(0);
        c.field = GROUPS[0].1.iter().position(|field| field.0 == key).unwrap();
        c.comparison = comparison;
        c
    }

    #[test]
    fn file_criteria_validate_ranges_and_preserve_phrases() {
        assert_eq!(
            rule("size", 1).append("", "1.5 GB").unwrap(),
            "size:>=1.5GB"
        );
        assert!(rule("size", 0).append("", ">2GB").is_err());
        assert!(rule("rating", 1).append("", "6").is_err());
        assert_eq!(rule("rating", 2).append("", "3").unwrap(), "rating:<=3");
        assert_eq!(
            rule("tag", 1).append("left OR right", "On hold").unwrap(),
            r#"(left OR right) -tag:"On hold""#
        );
        assert_eq!(
            rule("collection", 0).append("", "Contact sheets").unwrap(),
            r#"collection:"Contact sheets""#
        );
    }

    #[cfg(all(feature = "visual-test", debug_assertions))]
    #[gpui::test]
    fn build_a_file_rule_at_minimum_size(cx: &mut gpui::TestAppContext) {
        use crate::app::{Cmd, Dialog, tests::workspace};
        use gpui::{Modifiers, px, size};
        let (_home, view, cx) = workspace(cx);
        cx.simulate_resize(size(px(870.), px(560.)));
        view.update_in(cx, |s, w, cx| {
            s.command(Cmd::Search("alpha OR first".into()), w, cx);
            s.command(Cmd::Show(Dialog::Filter), w, cx);
        });
        for key in ["metadata-filter", "criterion-Name", "criterion-Extension"] {
            cx.run_until_parked();
            let bounds = cx.debug_bounds(key).expect(key);
            assert!(bounds.bottom() < px(560.));
            cx.simulate_click(bounds.center(), Modifiers::none());
        }
        cx.simulate_input("txt");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert_eq!(s.loc.search, r#"(alpha OR first) ext:"txt""#);
            assert_eq!(s.results.len(), 2);
        });
    }
}
