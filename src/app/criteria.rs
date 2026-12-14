//! A field picker builds ordinary search text. There is only one expression
//! to edit, bookmark or recall, even when mixing metadata and preset filters.
use super::*;
use opennf::browser::{top_level_terms, valid_comparison};

#[derive(Clone, Copy, Default)]
pub(super) struct Criterion {
    field: usize,
    comparison: usize,
    alternate: bool,
}

const FIELDS: &[(&str, &str)] = &[
    ("camera", "Camera"),
    ("make", "Maker"),
    ("lens", "Lens"),
    ("captured", "Capture date"),
    ("width", "Width"),
    ("height", "Height"),
    ("iso", "ISO"),
    ("aperture", "Aperture"),
    ("duration", "Duration"),
    ("codec", "Codec"),
    ("artist", "Artist"),
    ("album", "Album"),
    ("title", "Title"),
    ("genre", "Genre"),
    ("year", "Year"),
    ("bitrate", "Bit rate"),
    ("author", "Author"),
    ("keyword", "Keyword"),
    ("subject", "Subject"),
    ("pages", "Pages"),
    ("created", "Created"),
    ("modified", "Modified"),
    ("finder", "Finder tag"),
    ("label", "Label color"),
    ("shutter", "Shutter"),
    ("focal", "Focal length"),
    ("excerpt", "Excerpt"),
    ("hash", "SHA-256"),
];

impl Criterion {
    fn choices(self) -> &'static [(&'static str, &'static str)] {
        match FIELDS[self.field].0 {
            "created" | "modified" | "captured" => {
                &[("", "On"), (">=", "On or after"), ("<=", "On or before")]
            }
            "height" | "width" | "iso" | "duration" | "year" | "pages" | "bitrate" => {
                &[("", "Exactly"), (">=", "At least"), ("<=", "At most")]
            }
            "finder" | "label" => &[("", "Is"), ("-", "Is not")],
            "hash" => &[("", "Starts with"), ("-", "Doesn’t start with")],
            _ => &[("", "Contains"), ("-", "Doesn’t contain")],
        }
    }
    fn hint(self) -> &'static str {
        match FIELDS[self.field].0 {
            "created" | "modified" | "captured" => "Date  ·  YYYY-MM-DD",
            "duration" => "Duration  ·  seconds, M:SS or H:MM:SS",
            "label" => "Color  ·  red, orange, yellow, green, blue, purple, gray or none",
            "width" | "height" => "Pixels",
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
        let key = FIELDS[self.field].0;
        let cmp = self.choices()[self.comparison].0;
        let term = if self.choices().len() == 3 {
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
        .h(px(28.))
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
            self.dialog = Some(Dialog::Metadata(Criterion::default()));
            self.fill_fields(Default::default(), w, cx);
        }
    }

    pub(super) fn criteria_panel(&self, c: Criterion, cx: &Cx) -> Div {
        let mut panel = dialogs::modal("Filter by metadata", cx)
            .w(px(512.))
            .gap(px(11.));
        let select = |criterion: Criterion| {
            cx.listener(move |s, _: &ClickEvent, w, cx| {
                s.dialog = Some(Dialog::Metadata(criterion));
                s.fields[0].focus_handle(cx).focus(w, cx);
                cx.notify()
            })
        };
        let fields = FIELDS.chunks(4).enumerate().map(|(n, group)| {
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
            .child(col().gap(px(5.)).children(fields))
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
