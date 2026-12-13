//! Compute navigation by row number. A library can have thousands of distinct
//! tags and sources. The main viewport must never lay them all out on scroll.
use super::chrome::nav;
use super::*;

const KINDS: [Kind; 9] = [
    Kind::Image,
    Kind::Video,
    Kind::Audio,
    Kind::Document,
    Kind::Design,
    Kind::Archive,
    Kind::Code,
    Kind::Folder,
    Kind::Other,
];

#[derive(Clone, Copy)]
enum Group {
    Catalogs,
    Collections,
    Searches,
    Types,
    Tags,
}
impl Group {
    fn title(self) -> &'static str {
        match self {
            Self::Catalogs => "CATALOGS",
            Self::Collections => "COLLECTIONS",
            Self::Searches => "SAVED SEARCHES",
            Self::Types => "FILE TYPES",
            Self::Tags => "TAGS",
        }
    }
}

impl Workspace {
    fn group_rows(&self, group: Group) -> usize {
        if self.collapsed & (1 << group as u8) != 0 {
            return 0;
        }
        match group {
            Group::Catalogs => self.index.sources.len().max(1),
            Group::Collections => self.index.collections.len(),
            Group::Searches => self.prefs.saved.len(),
            Group::Types => KINDS.len(),
            Group::Tags => self.index.tag_count(),
        }
    }

    fn section(&self, group: Group, cx: &Cx) -> Div {
        let title = group.title();
        let open = self.collapsed & (1 << group as u8) == 0;
        let mut header = row().h(px(32.)).gap(px(2.)).pr(px(2.)).child(
            row()
                .id(title)
                .debug_selector(move || title.into())
                .pl(px(6.))
                .h_full()
                .flex_1()
                .gap(px(5.))
                .cursor_pointer()
                .child(glyph(if open { "down" } else { "next" }, 11., FAINT))
                .child(bold(title, 10.8, 0x969aa9))
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.collapsed ^= 1 << group as u8;
                    s.prefs.set("sections", &s.collapsed.to_string());
                    s.motion.cancel();
                    cx.notify();
                })),
        );
        let extra = match group {
            Group::Catalogs => Some(("new", "Add catalog", Cmd::New)),
            Group::Collections => Some((
                "new-collection",
                "New empty collection",
                Cmd::EmptyCollection,
            )),
            _ => None,
        };
        if let Some((id, tip, cmd)) = extra {
            header = header.child(
                icon_btn(id, "plus", tip, false)
                    .size(px(24.))
                    .on_click(click(cmd, cx)),
            );
        }
        header
    }
    fn navigation_count(&self) -> usize {
        5 + 3
            + usize::from(!self.prefs.saved.is_empty())
            + usize::from(self.index.tag_count() != 0)
            + [
                Group::Catalogs,
                Group::Collections,
                Group::Searches,
                Group::Types,
                Group::Tags,
            ]
            .into_iter()
            .map(|g| self.group_rows(g))
            .sum::<usize>()
    }
    fn nav_popup(
        &self,
        scope: Scope,
        cx: &Cx,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |s, e: &MouseDownEvent, w, cx| {
            if !matches!((&s.loc.scope,&scope),(Scope::Folder(a,_),Scope::Folder(b,_)) if a==b)
                && s.loc.scope != scope
            {
                s.command(Cmd::Scope(scope.clone()), w, cx);
            }
            s.command(Cmd::Show(Dialog::Navigation(e.position)), w, cx);
            cx.stop_propagation();
        })
    }
    fn navigation_row(&self, mut n: usize, cx: &Cx) -> AnyElement {
        let data = &self.index;
        if n == 0 {
            return row()
                .h(px(32.))
                .pl(px(10.))
                .child(bold("LIBRARY", 10.8, 0x969aa9))
                .into_any_element();
        }
        if n <= 4 {
            let (key, title, scope, count, tip) = match n {
                1 => (
                    "library",
                    "All Items",
                    Scope::All,
                    data.items.len(),
                    "Everything in your catalogs",
                ),
                2 => (
                    "clock",
                    "Recent Files",
                    Scope::Recent,
                    data.recent,
                    "Modified in the last 30 days",
                ),
                3 => (
                    "heart",
                    "Favorites",
                    Scope::Favorites,
                    data.favorites,
                    "Items marked as favorites",
                ),
                _ => (
                    "copy",
                    "Possible Duplicates",
                    Scope::Copies,
                    data.copies.len(),
                    "Matches by name and size, without comparing file contents",
                ),
            };
            let active = self.loc.scope == scope;
            return nav(key, key, title.into(), SOFT, active)
                .child(
                    label(count.to_string(), 11.5, if active { ACCENT } else { FAINT }).flex_none(),
                )
                .tooltip(move |_, cx| cx.new(|_| Tip(tip.to_string())).into())
                .on_click(click(Cmd::Scope(scope), cx))
                .into_any_element();
        }
        if n == 5 {
            return self.section(Group::Catalogs, cx).into_any_element();
        }
        n -= 6;
        if data.sources.is_empty() && n == 0 && self.group_rows(Group::Catalogs) > 0 {
            return nav(
                "add-source",
                "drive",
                "Add a folder or drive".into(),
                FAINT,
                false,
            )
            .on_click(click(Cmd::New, cx))
            .into_any_element();
        }
        if n < self.group_rows(Group::Catalogs) {
            let c = &data.sources[n];
            let selected = self.source().is_some_and(|s| s.id == c.id);
            let online = data.online.contains(&c.id);
            let tip = format!(
                "{}  ·  {}",
                c.root.display(),
                if online { "Online" } else { "Offline" }
            );
            return nav(
                ("source", c.id as usize),
                "drive",
                c.name.clone(),
                SOFT,
                selected,
            )
            .child(dot(if online { GOOD } else { FAINT }))
            .child(label(c.count.to_string(), 11.5, FAINT).flex_none())
            .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
            .on_mouse_down(
                MouseButton::Right,
                self.nav_popup(Scope::Folder(c.id, PathBuf::new()), cx),
            )
            .on_click(click(Cmd::Scope(Scope::Folder(c.id, PathBuf::new())), cx))
            .into_any_element();
        }
        n -= self.group_rows(Group::Catalogs);
        if n == 0 {
            return self.section(Group::Collections, cx).into_any_element();
        }
        if n <= self.group_rows(Group::Collections) {
            let c = &data.collections[n - 1];
            let scope = Scope::Collection(c.id);
            return nav(
                ("collection", c.id as usize),
                "collection",
                c.name.clone(),
                0x9caffc,
                self.loc.scope == scope,
            )
            .child(label(c.members.len().to_string(), 11.5, FAINT).flex_none())
            .on_mouse_down(MouseButton::Right, self.nav_popup(scope.clone(), cx))
            .on_click(click(Cmd::Scope(scope), cx))
            .into_any_element();
        }
        n -= self.group_rows(Group::Collections) + 1;
        if !self.prefs.saved.is_empty() {
            if n == 0 {
                return self.section(Group::Searches, cx).into_any_element();
            }
            if n <= self.group_rows(Group::Searches) {
                let q = &self.prefs.saved[n - 1];
                return nav(
                    ("saved", n),
                    "bookmark",
                    q.clone(),
                    SOFT,
                    self.loc.scope == Scope::All && self.loc.search == *q,
                )
                .on_click(click(Cmd::Search(q.clone()), cx))
                .into_any_element();
            }
            n -= self.group_rows(Group::Searches) + 1;
        }
        if n == 0 {
            return self.section(Group::Types, cx).into_any_element();
        }
        if n <= self.group_rows(Group::Types) {
            let kind = KINDS[n - 1];
            let count = data.counts.get(&kind).copied().unwrap_or(0);
            let (key, title, color) = kind_style(kind);
            return nav(
                key,
                key,
                title.into(),
                color,
                self.loc.scope == Scope::Kind(kind),
            )
            .child(label(count.to_string(), 11.5, FAINT).flex_none())
            .on_click(click(Cmd::Scope(Scope::Kind(kind)), cx))
            .into_any_element();
        }
        n -= self.group_rows(Group::Types) + 1;
        if n == 0 {
            return self.section(Group::Tags, cx).into_any_element();
        }
        let (tag, count) = data.tag_at(n - 1).expect("navigation row within tag count");
        let scope = Scope::Tag(tag.into());
        nav(("t", n), "tag", tag.into(), SOFT, self.loc.scope == scope)
            .child(label(count.to_string(), 11.5, FAINT))
            .on_click(click(Cmd::Scope(scope), cx))
            .into_any_element()
    }

    pub(super) fn sidebar(&self, cx: &Cx) -> Div {
        let side = uniform_list(
            "navigation",
            self.navigation_count(),
            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|n| {
                        col()
                            .w_full()
                            .h(px(33.))
                            .px(px(9.))
                            .child(s.navigation_row(n, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .flex_1()
        .min_h_0();
        col()
            .flex_none()
            .w(px(LEFT))
            .h_full()
            .bg(rgb(PANEL))
            .pt(px(6.))
            .border_r_1()
            .border_color(rgb(0x101115))
            .child(self.motion.sidebar(side, &self.side_scroll))
            .child(line())
            .child(
                row()
                    .px(px(9.))
                    .gap(px(2.))
                    .h(px(46.))
                    .flex_none()
                    .child(
                        nav("settings", "settings", "Settings".into(), SOFT, false)
                            .debug_selector(|| "settings".into())
                            .flex_1()
                            .on_click(click(Cmd::Settings, cx)),
                    )
                    .child(
                        icon_btn("actions", "actions", "All actions", false)
                            .on_click(click(Cmd::Show(Dialog::Actions), cx)),
                    )
                    .child(
                        icon_btn("help", "help", "Shortcuts and search", false)
                            .on_click(click(Cmd::Show(Dialog::Help), cx)),
                    ),
            )
    }
}
