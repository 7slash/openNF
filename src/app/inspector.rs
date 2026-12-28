//! The drive and path stay visible even when a long excerpt or EXIF block
//! scrolls. Ordinary organization only changes the local catalog.
use super::*;
use chrono::{Local, TimeZone};
use opennf::browser::{finder_label, valid_comparison};

const PREVIEW: u8 = 1;
const GENERAL: u8 = 2;
const METADATA: u8 = 4;
const NOTES: u8 = 8;

fn count(n: usize, kind: &str) -> String {
    format!("{n} {kind}{}", if n == 1 { "" } else { "s" })
}

fn same_day(field: &str, timestamp: i64) -> Option<String> {
    let day = Local.timestamp_opt(timestamp, 0).single()?;
    (timestamp != 0).then(|| format!("{field}:{}", day.format("%Y-%m-%d")))
}

fn metadata_query(key: &str, value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.contains(['"', '\n', '\r']) {
        return None;
    }
    let key = key.to_ascii_lowercase();
    let query = match key.as_str() {
        "captured" => format!("captured:{}", value.get(..10)?.replace(':', "-")),
        "bitrate" | "year" | "pages" | "iso" => {
            format!("{key}:{}", value.split_whitespace().next()?)
        }
        "duration" => format!("duration:{value}"),
        "focal length" => return Some(format!("focal:\"{value}\"")),
        "camera" | "make" | "lens" | "aperture" | "shutter" | "artist" | "album" | "title"
        | "genre" | "author" | "subject" | "keywords" | "codec" | "dimensions" => {
            return Some(format!("{key}:\"{value}\""));
        }
        _ => return None,
    };
    valid_comparison(&query).then_some(query)
}

fn meta(key: &str, value: impl Into<String>, query: Option<String>, cx: &Cx) -> Stateful<Div> {
    let value = value.into();
    let tooltip = if query.is_some() {
        "Click to copy · Right-click to find matching items"
    } else {
        "Click to copy"
    };
    row()
        .id(SharedString::from(format!("metadata-{key}")))
        .debug_selector({
            let key = key.to_string();
            move || format!("metadata-{key}")
        })
        .role(Role::Button)
        .aria_label(format!("Copy {key} · {value}"))
        .w_full()
        .flex_none()
        .items_start()
        .gap(px(8.))
        .py(px(3.))
        .px(px(3.))
        .rounded(px(4.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x30333c)))
        .tooltip(move |_, cx| cx.new(|_| Tip(tooltip.into())).into())
        .child(
            div()
                .w(px(77.))
                .flex_none()
                .whitespace_normal()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(rgb(FAINT))
                .child(key.to_owned()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(rgb(0xd7d9e1))
                .child(value.clone()),
        )
        .on_mouse_down(
            MouseButton::Right,
            context::popup(context::Target::Field(value.clone(), query), cx),
        )
        .on_click(click(Cmd::CopyText(value), cx))
}

impl Workspace {
    fn toggle_info(&mut self, flag: u8, cx: &mut Cx) {
        self.inspector_hidden ^= flag;
        self.prefs
            .set("inspector_hidden", &self.inspector_hidden.to_string());
        cx.notify();
    }

    fn info_title(&self, flag: u8, title: &'static str, cx: &Cx) -> Stateful<Div> {
        let open = self.inspector_hidden & flag == 0;
        row()
            .id(title)
            .debug_selector(move || format!("section-{title}"))
            .role(Role::Button)
            .aria_label(title)
            .aria_expanded(open)
            .flex_1()
            .h(px(24.))
            .gap(px(5.))
            .cursor_pointer()
            .rounded(px(4.))
            .hover(|s| s.bg(rgb(BAR)))
            .child(glyph(if open { "down" } else { "next" }, 13., SOFT))
            .child(bold(title, 12.5, TEXT))
            .on_click(cx.listener(move |s, _, _, cx| s.toggle_info(flag, cx)))
    }

    fn info_frame(&self, multiple: bool, cx: &Cx) -> Div {
        let hidden = self.inspector_hidden & PREVIEW != 0;
        col()
            .flex_none()
            .w(px(RIGHT))
            .h_full()
            .bg(rgb(PANEL))
            .border_l_1()
            .border_color(rgb(0x111216))
            .child(
                row()
                    .h(px(49.))
                    .px(px(14.))
                    .gap(px(4.))
                    .flex_none()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        bold(if multiple { "Selection" } else { "Inspector" }, 13., TEXT).flex_1(),
                    )
                    .when(multiple || self.mode != Mode::Gallery, |v| {
                        v.child(
                            icon_btn(
                                "toggle-preview",
                                "image",
                                if hidden {
                                    "Show preview"
                                } else {
                                    "Hide preview"
                                },
                                false,
                            )
                            .size(px(25.))
                            .debug_selector(|| "toggle-preview".into())
                            .on_click(cx.listener(|s, _, _, cx| s.toggle_info(PREVIEW, cx))),
                        )
                    })
                    .child(
                        icon_btn("copy-details", "copy", "Copy details", false)
                            .size(px(25.))
                            .on_click(click(Cmd::CopyAs(selection::CopyFormat::Details), cx)),
                    )
                    .child(
                        icon_btn("hide-info", "close", "Hide inspector", false)
                            .size(px(25.))
                            .on_click(click(Cmd::Inspector, cx)),
                    ),
            )
    }

    pub(super) fn inspector_preview(&self) -> bool {
        self.inspector && self.inspector_hidden & PREVIEW == 0 && self.selection_count() == 1
    }

    fn ratings(&self, rating: Option<u8>, cx: &Cx) -> Div {
        let favorite = self.favorite_title();
        let all = favorite == "Remove from Favorites";
        row()
            .w_full()
            .flex_none()
            .gap(px(1.))
            .children((1..=5u8).map(|n| {
                let on = rating.is_some_and(|r| r >= n);
                let clear = Some(n) == rating;
                let title = if clear {
                    "Clear rating".into()
                } else {
                    format!("Rate {n} of 5")
                };
                row()
                    .id(("rating", n as usize))
                    .size(px(26.))
                    .justify_center()
                    .role(Role::Button)
                    .aria_label(title.clone())
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(LINE)))
                    .tooltip(move |_, cx| cx.new(|_| Tip(title.clone())).into())
                    .child(glyph(
                        if on { "rated" } else { "star" },
                        17.,
                        if on { GOLD } else { FAINT },
                    ))
                    .on_click(click(Cmd::Rate(if clear { 0 } else { n }), cx))
            }))
            .when(rating.is_none(), |e| {
                e.child(label("Mixed", 11.5, SOFT).ml(px(4.)))
            })
            .child(div().flex_1())
            .child(
                row()
                    .id("favorite")
                    .size(px(28.))
                    .justify_center()
                    .role(Role::Button)
                    .aria_label(favorite)
                    .cursor_pointer()
                    .rounded(px(5.))
                    .hover(|s| s.bg(rgb(LINE)))
                    .tooltip(move |_, cx| cx.new(|_| Tip(favorite.into())).into())
                    .child(glyph(
                        if all { "loved" } else { "heart" },
                        18.,
                        if all { RED } else { SOFT },
                    ))
                    .on_click(click(Cmd::Favorite, cx)),
            )
    }

    fn drive_footer(&self, item: &Item, cx: &Cx) -> Div {
        let source = self.index.source(item.catalog_id).unwrap();
        let online = self.index.online.contains(&source.id);
        let location = self
            .prefs
            .tree
            .cards
            .get(&source.id)
            .map(|c| &c.location)
            .filter(|s| !s.is_empty());
        let path = shell_path(source.root.join(&item.path))
            .display()
            .to_string();
        let hint = format!("{} · Scanned {}", source.name, date(source.scanned, true));
        let info = Cmd::Show(Dialog::CatalogDetails(source.id));
        let container = self.index.container(item);
        let mut buttons = row().gap(px(8.)).w_full().mt(px(4.));
        if item.archived {
            buttons = buttons.child(
                button("locate-archive", "Show Archive", "archive", false)
                    .flex_1()
                    .on_click(click(Cmd::LocateArchive, cx)),
            );
        } else if online {
            buttons = buttons.child(
                button("reveal", "Reveal", "folder", false)
                    .flex_1()
                    .on_click(click(Cmd::Reveal, cx)),
            );
        } else {
            buttons = buttons.child(
                button("drive-info", "Drive Info", "drive", false)
                    .flex_1()
                    .on_click(click(info.clone(), cx)),
            );
        }
        if container || self.can_use_original(item) {
            buttons = buttons.child(
                button(
                    "open",
                    if container { "Browse" } else { "Open" },
                    if container { "next" } else { "open" },
                    false,
                )
                .flex_1()
                .on_click(click(Cmd::Open, cx)),
            );
        } else if !item.archived {
            buttons = buttons.child(
                button("show-folder", "In Catalog", "folder", false)
                    .flex_1()
                    .on_click(click(Cmd::Locate, cx)),
            );
        }
        col()
            .flex_none()
            .w_full()
            .border_t_1()
            .border_color(rgb(LINE))
            .bg(rgb(0x23252b))
            .px(px(13.))
            .pt(px(9.))
            .pb(px(12.))
            .gap(px(5.))
            .child(
                row()
                    .gap(px(6.))
                    .w_full()
                    .child(
                        row()
                            .id("source-info")
                            .debug_selector(|| "source-info".into())
                            .role(Role::Button)
                            .aria_label(format!("Catalog information · {hint}"))
                            .tooltip(move |_, cx| cx.new(|_| Tip(hint.clone())).into())
                            .flex_1()
                            .min_w_0()
                            .gap(px(6.))
                            .cursor_pointer()
                            .rounded(px(4.))
                            .hover(|e| e.bg(rgb(LINE)))
                            .h(px(24.))
                            .child(glyph("drive", 15., SOFT))
                            .child(bold(source.name.clone(), 12., TEXT).flex_1().min_w_0())
                            .child(dot(if online { GOOD } else { GOLD }))
                            .child(
                                label(
                                    if online { "Online" } else { "Offline" },
                                    11.5,
                                    if online { SOFT } else { GOLD },
                                )
                                .flex_none(),
                            )
                            .on_click(click(info, cx))
                            .on_mouse_down(
                                MouseButton::Right,
                                context::popup(context::Target::Catalog(source.id), cx),
                            ),
                    )
                    .child(
                        icon_btn("copy-path", "copy", "Copy full path", false)
                            .size(px(23.))
                            .on_click(click(Cmd::Copy, cx)),
                    ),
            )
            .when_some(location, |e, value| {
                e.child(
                    label(value.clone(), 12., if online { SOFT } else { GOLD })
                        .id("physical-location")
                        .debug_selector(|| "physical-location".into())
                        .tooltip({
                            let value = value.clone();
                            move |_, cx| cx.new(|_| Tip(value.clone())).into()
                        }),
                )
            })
            .child(
                label(path.clone(), 11.5, SOFT)
                    .id("catalog-path")
                    .text_ellipsis_start()
                    .role(Role::Button)
                    .aria_label(format!("Show in catalog · {path}"))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(ACCENT)))
                    .tooltip(move |_, cx| cx.new(|_| Tip(path.clone())).into())
                    .on_click(click(Cmd::Locate, cx))
                    .on_mouse_down(MouseButton::Right, context::current(cx)),
            )
            .child(buttons)
    }

    fn general_info(&self, item: &Item, cx: &Cx) -> Div {
        let mut general =
            col()
                .flex_none()
                .child(row().child(self.info_title(GENERAL, "File information", cx)));
        if self.inspector_hidden & GENERAL != 0 {
            return general;
        }
        let kind = item.kind.label();
        let suffix = ext(item);
        let (kind, query) = if !suffix.is_empty() && item.kind != Kind::Folder {
            (
                format!("{kind}  ·  {}", suffix.to_uppercase()),
                (!suffix.contains(['"', '\r', '\n'])).then(|| format!("ext:\"{suffix}\"")),
            )
        } else {
            (
                kind.to_owned(),
                Some(format!("kind:{}", kind.to_ascii_lowercase())),
            )
        };
        let size = if self.index.container(item) {
            let children = self.index.children(item.catalog_id, &item.path).len();
            format!("{}  ·  {}", byte_size(item.size), count(children, "item"))
        } else {
            byte_size(item.size)
        };
        general = general
            .child(meta("Kind", kind, query, cx))
            .child(meta("Size", size, Some(format!("size:{}", item.size)), cx))
            .child(meta(
                "Modified",
                date(item.modified, true),
                same_day("modified", item.modified),
                cx,
            ));
        if item.created != 0 {
            general = general.child(meta(
                "Created",
                date(item.created, true),
                same_day("created", item.created),
                cx,
            ));
        }
        if item.archived {
            general = general.child(meta(
                "Storage",
                "Inside archive",
                Some("is:archived".into()),
                cx,
            ));
        }
        if let Some(hash) = &item.checksum {
            let checksum = hash.clone();
            general = general.child(
                row()
                    .gap(px(8.))
                    .pl(px(3.))
                    .child(label("SHA-256", 12., FAINT).w(px(77.)).flex_none())
                    .child(
                        label(hash.clone(), 12., SOFT)
                            .id("hash")
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis_middle()
                            .tooltip(move |_, cx| cx.new(|_| Tip(checksum.clone())).into()),
                    )
                    .child(
                        icon_btn("copy-sha256", "copy", "Copy SHA-256", false)
                            .debug_selector(|| "copy-sha256".into())
                            .size(px(22.))
                            .on_click(click(Cmd::CopyText(hash.clone()), cx)),
                    ),
            );
            if self.index.verified.contains(&self.results[self.selected]) {
                general = general.child(
                    row()
                        .gap(px(8.))
                        .pl(px(3.))
                        .py(px(3.))
                        .child(label("Duplicates", 12., FAINT).w(px(77.)).flex_none())
                        .child(
                            label("Show matching files", 12., ACCENT)
                                .id("show-verified-copies")
                                .role(Role::Button)
                                .aria_label("Show files with this SHA-256")
                                .debug_selector(|| "show-verified-copies".into())
                                .cursor_pointer()
                                .on_click(click(Cmd::Search(format!("hash:{hash}")), cx)),
                        ),
                );
            }
        }
        if self.index.has_copy_candidates(self.results[self.selected]) {
            general = general.child(
                button("compare-copies", "Compare Copies…", "copy", false)
                    .debug_selector(|| "compare-copies".into())
                    .mt(px(4.))
                    .w_full()
                    .on_click(click(Cmd::CompareCopies, cx)),
            );
        }
        let editable = self.can_write_finder(item);
        if !item.archived && (editable || !item.finder_tags.is_empty() || item.finder_color != 0) {
            general = general.child(
                row()
                    .gap(px(8.))
                    .pl(px(3.))
                    .child(label("Finder label", 12., FAINT).w(px(77.)).flex_none())
                    .when(item.finder_color != 0, |e| {
                        e.child(dot(views::label_color(item.finder_color)))
                    })
                    .child(label(finder_label(item.finder_color), 12., SOFT).flex_1())
                    .when(editable, |e| {
                        e.child(
                            icon_btn(
                                "edit-finder",
                                "edit",
                                "Edit tags and color on the original",
                                false,
                            )
                            .size(px(23.))
                            .on_click(click(Cmd::FinderTags, cx)),
                        )
                    }),
            );
            if !item.finder_tags.is_empty() {
                let query = (!item.finder_tags.contains([',', '"']))
                    .then(|| format!("finder:\"{}\"", item.finder_tags));
                general = general.child(meta("Finder tags", item.finder_tags.clone(), query, cx));
            }
        }
        if !item.finder_comment.is_empty() {
            let value = item.finder_comment.to_string();
            let query = (!value.contains(['"', '\r', '\n']) && value.len() <= 256)
                .then(|| format!("comment:\"{value}\""));
            general = general.child(meta("Finder comment", value, query, cx));
        }
        general
    }

    fn annotations(&self, item: &Item, cx: &Cx) -> Div {
        let mut body = col().flex_none().gap(px(6.)).child(
            row()
                .child(self.info_title(NOTES, "Tags & notes", cx))
                .child(
                    icon_btn("edit", "edit", "Edit tags and note", false)
                        .debug_selector(|| "edit-annotation".into())
                        .size(px(24.))
                        .on_click(click(Cmd::Edit, cx)),
                ),
        );
        if self.inspector_hidden & NOTES != 0 {
            return body;
        }
        if item.tags.is_empty() && item.note.is_empty() {
            body = body.child(
                label("Add tags or a note…", 12., SOFT)
                    .id("empty-note")
                    .pl(px(3.))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(ACCENT)))
                    .on_click(click(Cmd::Edit, cx)),
            );
        } else {
            if !item.tags.is_empty() {
                body = body.child(row().flex_wrap().gap(px(5.)).children(
                    tags(&item.tags).enumerate().map(|(n, t)| {
                        label(t.to_owned(), 11.5, ACCENT)
                            .id(("tag", n))
                            .max_w_full()
                            .bg(rgb(ACTIVE))
                            .role(Role::Button)
                            .aria_label(format!("Show items tagged {t}"))
                            .rounded(px(5.))
                            .px(px(7.))
                            .py(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(0x394f78)))
                            .on_mouse_down(
                                MouseButton::Right,
                                context::popup(context::Target::Tag(t.into()), cx),
                            )
                            .on_click(click(Cmd::Scope(Scope::Tag(t.into())), cx))
                    }),
                ));
            }
            if !item.note.is_empty() {
                body = body.child(
                    div()
                        .id("note")
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(rgb(SOFT))
                        .cursor_pointer()
                        .hover(|s| s.text_color(rgb(TEXT)))
                        .child(item.note.clone())
                        .on_click(click(Cmd::Edit, cx))
                        .on_mouse_down(
                            MouseButton::Right,
                            context::popup(context::Target::Field(item.note.clone(), None), cx),
                        ),
                );
            }
        }
        body
    }

    fn memberships(&self, item: &Item, cx: &Cx) -> Div {
        let mut members = self
            .index
            .collections
            .iter()
            .filter(|c| c.members.contains(&item.id))
            .peekable();
        let title = if members.peek().is_some() {
            "Manage collections…"
        } else {
            "Add to collection…"
        };
        col()
            .flex_none()
            .gap(px(4.))
            .children(members.take(8).map(|c| {
                row()
                    .id(("collection-link", c.id as usize))
                    .gap(px(7.))
                    .h(px(23.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(BAR)))
                    .child(glyph("collection", 14., SOFT))
                    .child(label(c.name.clone(), 12., TEXT).flex_1())
                    .child(glyph("next", 13., FAINT))
                    .on_mouse_down(
                        MouseButton::Right,
                        context::popup(context::Target::Collection(c.id), cx),
                    )
                    .on_click(click(Cmd::Scope(Scope::Collection(c.id)), cx))
            }))
            .child(
                row()
                    .id("organize")
                    .debug_selector(|| "organize".into())
                    .gap(px(7.))
                    .h(px(24.))
                    .cursor_pointer()
                    .child(glyph("plus", 15., ACCENT))
                    .child(label(title, 12., ACCENT))
                    .on_click(click(Cmd::Organize, cx)),
            )
    }

    pub(super) fn inspector(&self, cx: &Cx) -> Div {
        if self.selection_count() > 1 {
            return self.selection_panel(cx);
        }
        let item = self.current().unwrap();
        let full_name = name(item).into_owned();
        let mut content = col()
            .id(("item-info", item.id as usize))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(13.))
            .py(px(12.))
            .gap(px(8.));
        if self.mode != Mode::Gallery && self.inspector_preview() {
            content = content.child(
                div()
                    .id("preview")
                    .flex_none()
                    .w_full()
                    .h(px(144.))
                    .when(item.kind != Kind::Folder, |e| e.bg(rgb(0x15161a)))
                    .rounded(px(7.))
                    .overflow_hidden()
                    .cursor_pointer()
                    .child(self.photo_preview(item, Some(48.)))
                    .on_mouse_down(MouseButton::Right, context::current(cx))
                    .on_click(click(Cmd::Mode(Mode::Gallery), cx)),
            );
        }
        content = content
            .child(
                bold(full_name.clone(), 14., TEXT)
                    .id("item-name")
                    .flex_none()
                    .text_ellipsis_middle()
                    .tooltip(move |_, cx| cx.new(|_| Tip(full_name.clone())).into())
                    .on_mouse_down(MouseButton::Right, context::current(cx)),
            )
            .child(self.ratings(Some(item.rating), cx))
            .child(line())
            .child(self.general_info(item, cx));
        if !item.details.is_empty() {
            content = content.child(line()).child(
                row()
                    .flex_none()
                    .child(self.info_title(METADATA, "Metadata", cx)),
            );
            if self.inspector_hidden & METADATA == 0 {
                content =
                    content.child(col().flex_none().children(item.details.lines().map(|line| {
                        let (key, value) = line.split_once(": ").unwrap_or(("Details", line));
                        meta(key, value, metadata_query(key, value), cx)
                    })));
            }
        }
        content = content
            .child(line())
            .child(self.annotations(item, cx))
            .child(self.memberships(item, cx));
        self.info_frame(false, cx)
            .child(self.motion.inspector(content, item.id))
            .child(self.drive_footer(item, cx))
    }

    fn selection_panel(&self, cx: &Cx) -> Div {
        let n = self.selection_count();
        let summary = self.summary();
        let mut body = col()
            .id("many-items")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .p(px(14.))
            .gap(px(10.));
        if self.inspector_hidden & PREVIEW == 0 {
            let mut positions = self
                .selection
                .as_ref()
                .unwrap()
                .positions()
                .take(4)
                .collect::<Vec<_>>();
            positions.sort_unstable();
            body = body.child(row().w_full().h(px(62.)).flex_none().gap(px(4.)).children(
                positions.into_iter().map(|pos| {
                    let item = &self.index.items[self.results[pos]];
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .rounded(px(5.))
                        .overflow_hidden()
                        .when(item.kind != Kind::Folder, |v| v.bg(rgb(0x15161a)))
                        .child(self.preview(item, 24.))
                }),
            ));
        }
        body = body
            .child(bold(format!("{n} items selected"), 16., TEXT).flex_none())
            .child(self.ratings(summary.and_then(|s| s.rating), cx))
            .child(line());
        if let Some(s) = summary {
            let mut stats = col()
                .flex_none()
                .child(meta(
                    "Contents",
                    format!(
                        "{} · {}",
                        count(n - s.folders, "file"),
                        count(s.folders, "folder")
                    ),
                    None,
                    cx,
                ))
                .child(meta("Indexed size", byte_size(s.bytes), None, cx))
                .child(meta(
                    "Sources",
                    format!(
                        "{} · {} offline",
                        count(s.catalogs, "catalog"),
                        n - s.online
                    ),
                    None,
                    cx,
                ));
            if s.archived > 0 {
                stats = stats.child(meta("In archives", count(s.archived, "item"), None, cx));
            }
            if s.seconds > 0 {
                stats = stats.child(meta(
                    "Duration",
                    format!(
                        "{}:{:02}:{:02}",
                        s.seconds / 3600,
                        s.seconds / 60 % 60,
                        s.seconds % 60
                    ),
                    None,
                    cx,
                ));
            }
            if s.favorites > 0 {
                stats = stats.child(meta(
                    "Favorites",
                    format!("{} of {n}", s.favorites),
                    None,
                    cx,
                ));
            }
            if s.notes > 0 {
                stats = stats.child(meta("With notes", format!("{} of {n}", s.notes), None, cx));
            }
            if !s.tags.is_empty() {
                let common = s
                    .tags
                    .iter()
                    .take_while(|(_, k)| *k == n)
                    .map(|(tag, _)| tag.as_str())
                    .take(6)
                    .collect::<Vec<_>>();
                stats = stats.child(meta(
                    "Shared tags",
                    if common.is_empty() {
                        "None".into()
                    } else {
                        common.join(", ")
                    },
                    None,
                    cx,
                ));
            }
            body = body.child(stats);
        } else {
            body = body.child(label("Calculating selection…", 12., SOFT).flex_none());
        }
        body = body.child(line());
        for (id, title, icon, cmd) in [
            ("batch-edit", "Edit Tags and Notes…", "tag", Cmd::Edit),
            (
                "batch-organize",
                "Manage Collections…",
                "collection",
                Cmd::Organize,
            ),
            ("batch-fav", self.favorite_title(), "heart", Cmd::Favorite),
            ("batch-copy", "Copy Paths", "copy", Cmd::Copy),
            (
                "batch-export",
                "Export Selection…",
                "export",
                Cmd::ExportSelection,
            ),
        ] {
            body = body.child(
                button(id, title, icon, false)
                    .w_full()
                    .justify_start()
                    .on_click(click(cmd, cx)),
            );
        }
        if let Scope::Collection(id) = self.loc.scope {
            body = body.child(
                button("remove-members", "Remove from Collection", "minus", false)
                    .w_full()
                    .justify_start()
                    .on_click(click(Cmd::Membership(id, false), cx)),
            );
        }
        self.info_frame(true, cx)
            .child(self.motion.inspector(body, -1))
            .child(
                row()
                    .flex_none()
                    .p(px(12.))
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(
                        button("collapse-selection", "Keep Current Item", "minus", false)
                            .flex_1()
                            .on_click(click(Cmd::ClearSelection, cx)),
                    ),
            )
    }
}

#[cfg(all(test, feature = "visual-test", debug_assertions))]
mod tests {
    use super::{GENERAL, PREVIEW};
    use crate::app::{Settings, tests::workspace};
    use gpui::{Modifiers, MouseButton, TestAppContext, px, size};

    #[gpui::test]
    fn inspector_fields_copy_search_and_keep_section_preferences(cx: &mut TestAppContext) {
        let (home, view, cx) = workspace(cx);
        cx.simulate_resize(size(px(870.), px(560.)));
        let toggle = cx.debug_bounds("toggle-preview").unwrap().center();
        cx.simulate_click(toggle, Modifiers::none());
        let kind = cx.debug_bounds("metadata-Kind").unwrap().center();
        cx.simulate_click(kind, Modifiers::none());
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "Document  ·  TXT"
        );
        cx.simulate_mouse_down(kind, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(kind, MouseButton::Right, Modifiers::none());
        assert!(cx.debug_bounds("menu-Copy Value").is_some());
        let search = cx.debug_bounds("menu-Find Matching Items").unwrap();
        assert!(search.right() <= px(870.) && search.bottom() <= px(560.));
        cx.simulate_click(search.center(), Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert_eq!(s.loc.search, r#"ext:"txt""#);
            assert_eq!(s.results.len(), 2);
            assert!(!s.inspector_preview());
        });
        let header = cx
            .debug_bounds("section-File information")
            .unwrap()
            .center();
        cx.simulate_click(header, Modifiers::none());
        assert!(cx.debug_bounds("metadata-Kind").is_none());
        let settings = Settings::open(&home.0.join("db")).unwrap();
        assert_eq!(
            settings.get("inspector_hidden"),
            (PREVIEW | GENERAL).to_string()
        );
        cx.simulate_click(header, Modifiers::none());
        assert!(cx.debug_bounds("metadata-Kind").is_some());
    }
}
