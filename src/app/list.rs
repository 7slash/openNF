//! List view keeps its presentation preferences separate from a search. The
//! expansion set uses persistent item IDs, so a sort or refresh can reuse it.
use super::*;

#[derive(Default)]
pub(super) struct List {
    pub expanded: Arc<HashSet<i64>>,
    pub choosing: bool,
    pub multi_catalog: bool,
    fields: Option<Vec<Sort>>,
    widths: [Option<u16>; Sort::ALL.len()],
    resize: Option<Resize>,
}

// Fixed-width columns are anchored to the right. Resize one by moving its
// left edge, keeping the remaining columns in place and the name flexible.
struct Resize {
    field: Sort,
    origin: Pixels,
    start: f32,
    limit: f32,
    visible: Vec<(Sort, f32)>,
}

struct ColumnDrag;
const NAME_AND_INSETS: f32 = 214.;
const MAX_WIDTH: u16 = 640;

fn min_width(field: Sort) -> u16 {
    match field {
        Sort::Modified | Sort::Created => 90,
        Sort::Rating | Sort::Label => 68,
        Sort::Extension | Sort::Checksum => 80,
        _ => 60,
    }
}

const DEFAULT_FIELDS: [Sort; 5] = [
    Sort::Kind,
    Sort::Size,
    Sort::Modified,
    Sort::Rating,
    Sort::Created,
];
const CROSS_CATALOG_FIELDS: [Sort; 6] = [
    Sort::Catalog,
    Sort::Size,
    Sort::Modified,
    Sort::Kind,
    Sort::Rating,
    Sort::Created,
];

impl List {
    pub fn load(prefs: &Settings) -> Self {
        let stored = prefs.get("list_columns");
        let mut fields = Vec::new();
        for label in stored.split(',') {
            if let Some(field) = Sort::ALL.into_iter().find(|f| f.label() == label)
                && field != Sort::Name
                && !fields.contains(&field)
            {
                fields.push(field);
            }
        }
        let mut widths = [None; Sort::ALL.len()];
        for entry in prefs.get("list_widths").split(',') {
            if let Some((label, pixels)) = entry.split_once('=')
                && let Some(field) = Sort::ALL.into_iter().find(|f| f.label() == label)
                && field != Sort::Name
                && let Ok(width) = pixels.parse::<u16>()
            {
                widths[field as usize] = Some(width.clamp(min_width(field), MAX_WIDTH));
            }
        }
        Self {
            fields: (!stored.is_empty()).then_some(fields),
            widths,
            ..Self::default()
        }
    }

    fn fields(&self) -> &[Sort] {
        self.fields.as_deref().unwrap_or(if self.multi_catalog {
            &CROSS_CATALOG_FIELDS
        } else {
            &DEFAULT_FIELDS
        })
    }

    fn toggle(&mut self, field: Sort) {
        if self.fields.is_none() {
            self.fields = Some(self.fields().to_vec());
        }
        let fields = self.fields.as_mut().unwrap();
        if let Some(i) = fields.iter().position(|&f| f == field) {
            fields.remove(i);
        } else {
            // The column just requested should get priority on a narrow window.
            fields.insert(0, field);
        }
    }

    fn save(&self, prefs: &Settings) {
        let value = self.fields.as_ref().map(|fields| {
            std::iter::once(Sort::Name)
                .chain(fields.iter().copied())
                .map(Sort::label)
                .collect::<Vec<_>>()
                .join(",")
        });
        prefs.set("list_columns", value.as_deref().unwrap_or_default());
    }

    fn save_widths(&self, prefs: &Settings) {
        let values = Sort::ALL
            .into_iter()
            .filter_map(|f| self.widths[f as usize].map(|w| format!("{}={w}", f.label())))
            .collect::<Vec<_>>()
            .join(",");
        prefs.set("list_widths", &values);
    }

    pub fn headers(&self, width: f32) -> Vec<(Sort, f32)> {
        if let Some(resize) = &self.resize {
            return resize.visible.clone();
        }
        // Keep room for the disclosure triangle, preview and filename.
        let mut free = width - NAME_AND_INSETS;
        let mut headers = vec![(Sort::Name, 0.)];
        for &field in self.fields() {
            let size = match field {
                Sort::Name => continue,
                Sort::Size | Sort::Rating | Sort::Label => 84.,
                Sort::Kind | Sort::Extension => 95.,
                Sort::Modified | Sort::Created => 120.,
                Sort::Tags | Sort::Catalog | Sort::Checksum => 132.,
                Sort::Path => 172.,
            };
            let size = self.widths[field as usize].map_or(size, f32::from);
            let minimum = match field {
                Sort::Kind => 570.,
                Sort::Modified => 440.,
                Sort::Rating => 700.,
                Sort::Created => 875.,
                _ => 0.,
            };
            if free >= size + 10. && (self.fields.is_some() || width >= minimum) {
                headers.push((field, size));
                free -= size + 10.;
            }
        }
        headers
    }
}

impl Workspace {
    pub(super) fn browsing_folder(&self) -> bool {
        matches!(self.loc.scope, Scope::Folder(..))
            && self.loc.search.trim().is_empty()
            && !self.loc.recursive
    }

    pub(super) fn expanded_folders(&self) -> Option<Arc<HashSet<i64>>> {
        (self.mode == Mode::List && !self.list.expanded.is_empty())
            .then(|| self.list.expanded.clone())
    }

    /// A child selected in an expanded row should still be visible when
    /// switching to a flat view. Back will return to the original directory.
    pub(super) fn leave_tree(&mut self) {
        if self.query.is_some() {
            return;
        }
        if let Some(item) = self.current()
            && let Some(parent) = item.path.parent()
            && let Scope::Folder(id, path) = &self.loc.scope
            && *id == item.catalog_id
            && parent != path
        {
            let scope = Scope::Folder(*id, parent.to_owned());
            self.past.push(self.visit());
            self.next.clear();
            self.loc.scope = scope;
        }
    }

    fn toggle_folder(&mut self, pos: usize, cx: &mut Cx) {
        if self.query.is_some() || self.mode != Mode::List || !self.browsing_folder() {
            return;
        }
        let Some(&idx) = self.results.get(pos) else {
            return;
        };
        let item = &self.index.items[idx];
        let id = item.id;
        let expanded = Arc::make_mut(&mut self.list.expanded);
        if !expanded.remove(&id) {
            expanded.insert(id);
        }
        self.step(pos);
        self.rebuild(Some(id), cx);
        cx.notify();
    }

    pub(super) fn list_arrow(&mut self, key: &str, cx: &mut Cx) -> bool {
        if self.mode != Mode::List || self.query.is_some() {
            return false;
        }
        if key == "escape" && self.list.choosing {
            self.list.choosing = false;
            cx.notify();
            return true;
        }
        if !matches!(key, "left" | "right") || !self.browsing_folder() {
            return false;
        }
        let Some(item) = self.current() else {
            return false;
        };
        if self.index.container(item)
            && !self.index.children(item.catalog_id, &item.path).is_empty()
            && self.list.expanded.contains(&item.id) == (key == "left")
        {
            self.toggle_folder(self.selected, cx);
            return true;
        }
        if key == "left"
            && let Some(parent) = item.path.parent()
            && let Scope::Folder(_, base) = &self.loc.scope
            && parent != base
            && let Some(pos) = self.results[..self.selected]
                .iter()
                .rposition(|&idx| self.index.items[idx].path == parent)
        {
            self.step(pos);
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn disclosure(&self, item: &Item, pos: usize, cx: &Cx) -> Div {
        let Scope::Folder(_, base) = &self.loc.scope else {
            return div();
        };
        let depth = item
            .path
            .strip_prefix(base)
            .map_or(0, |path| path.components().count().saturating_sub(1));
        let marker = row().pl(px(depth.min(6) as f32 * 14.)).flex_none();
        if !self.index.container(item)
            || self.index.children(item.catalog_id, &item.path).is_empty()
        {
            return marker.child(div().w(px(18.)));
        }
        let open = self.list.expanded.contains(&item.id);
        marker.child(
            icon_btn(
                ("disclose", pos),
                if open { "down" } else { "next" },
                if open { "Collapse" } else { "Expand" },
                false,
            )
            .size(px(18.))
            .role(Role::Button)
            .aria_expanded(open)
            .aria_label(if open {
                "Collapse folder"
            } else {
                "Expand folder"
            })
            .debug_selector(move || format!("disclose-{pos}"))
            .on_click(cx.listener(move |s, _, w, cx| {
                cx.stop_propagation();
                s.focus.focus(w, cx);
                s.toggle_folder(pos, cx);
            })),
        )
    }

    fn move_divider(&mut self, x: Pixels, cx: &mut Cx) {
        let Some(resize) = self.list.resize.as_mut() else {
            return;
        };
        let size = (resize.start + f32::from(resize.origin - x))
            .round()
            .clamp(f32::from(min_width(resize.field)), resize.limit);
        if let Some((_, w)) = resize
            .visible
            .iter_mut()
            .find(|(field, _)| *field == resize.field)
        {
            *w = size;
        }
        cx.notify();
    }

    fn release_divider(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Cx) {
        if self.list.resize.is_none() {
            return;
        }
        self.move_divider(event.position.x, cx);
        if let Some(resize) = self.list.resize.take()
            && let Some((_, width)) = resize
                .visible
                .iter()
                .find(|(field, _)| *field == resize.field)
            && *width != resize.start
        {
            self.list.widths[resize.field as usize] = Some(*width as u16);
            self.list.save_widths(&self.prefs);
        }
    }

    pub(super) fn list_header(&self, headers: &[(Sort, f32)], viewport: f32, cx: &Cx) -> Div {
        let available = (viewport
            - NAME_AND_INSETS
            - headers.iter().skip(1).map(|(_, w)| w + 10.).sum::<f32>())
        .max(0.)
        .floor();
        let mut header = row()
            .id("list-header")
            .flex_none()
            .w_full()
            .h(px(30.))
            .px(px(15.))
            .bg(rgb(0x24252a))
            .border_b_1()
            .border_color(rgb(LINE))
            .on_drag_move(cx.listener(|s, e: &DragMoveEvent<ColumnDrag>, _, cx| {
                s.move_divider(e.event.position.x, cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release_divider))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release_divider))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|s, _, _, cx| {
                    s.list.choosing = true;
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        for &(sort, width) in headers {
            let active = sort == self.sort;
            if sort != Sort::Name {
                let dragging = self.list.resize.as_ref().is_some_and(|r| r.field == sort);
                header = header.child(
                    row()
                        .id(("resize", sort as usize))
                        .debug_selector(move || format!("resize-{}", sort.label()))
                        .w(px(10.))
                        .h_full()
                        .flex_none()
                        .justify_center()
                        .cursor_col_resize()
                        .hover(|s| s.bg(rgb(ACTIVE)))
                        .tooltip(move |_, cx| {
                            cx.new(|_| {
                                Tip(format!("Drag to resize {} · {width:.0} px", sort.label()))
                            })
                            .into()
                        })
                        .child(
                            div()
                                .w(px(if dragging { 2. } else { 1. }))
                                .h(px(16.))
                                .bg(rgb(if dragging { ACCENT } else { 0x464852 })),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                s.list.resize = Some(Resize {
                                    field: sort,
                                    origin: e.position.x,
                                    start: width,
                                    limit: (width + available).min(f32::from(MAX_WIDTH)),
                                    visible: s.list.headers(viewport),
                                });
                                cx.notify();
                            }),
                        )
                        .on_drag(ColumnDrag, |_, _, _, cx| cx.new(|_| Empty)),
                );
            }
            header = header.child(
                row()
                    .id(sort.label())
                    .cursor_pointer()
                    .h_full()
                    .gap(px(5.))
                    .when(width == 0., |e| e.flex_1())
                    .when(width > 0., |e| e.w(px(width)).flex_none())
                    .when(sort == Sort::Name, |e| {
                        e.child(
                            icon_btn(
                                "list-columns",
                                "columns",
                                "Choose list columns",
                                self.list.choosing,
                            )
                            .debug_selector(|| "list-columns".into())
                            .role(Role::Button)
                            .aria_label("Choose list columns")
                            .aria_expanded(self.list.choosing)
                            .size(px(22.))
                            .on_click(cx.listener(|s, _, _, cx| {
                                cx.stop_propagation();
                                s.list.choosing = !s.list.choosing;
                                cx.notify();
                            })),
                        )
                    })
                    .child(bold(sort.label(), 11.5, if active { ACCENT } else { SOFT }))
                    .when(active, |e| {
                        e.child(glyph(if self.desc { "down" } else { "up" }, 11., ACCENT))
                    })
                    .on_click(click(Cmd::Sort(sort), cx)),
            );
        }
        let panel = col().w_full().flex_none().child(header);
        if !self.list.choosing {
            return panel;
        }
        let picker =
            row()
                .w_full()
                .flex_wrap()
                .gap(px(5.))
                .children(Sort::ALL.into_iter().skip(1).map(|sort| {
                    let enabled = self.list.fields().contains(&sort);
                    let visible = headers.iter().any(|&(field, _)| field == sort);
                    row()
                        .id(("column", sort as usize))
                        .role(Role::CheckBox)
                        .aria_label(sort.label())
                        .aria_toggled(enabled.into())
                        .debug_selector(move || format!("column-{}", sort.label()))
                        .cursor_pointer()
                        .gap(px(4.))
                        .px(px(7.))
                        .h(px(25.))
                        .rounded(px(5.))
                        .bg(rgb(if enabled { ACTIVE } else { BASE }))
                        .hover(|s| s.bg(rgb(0x393f4d)))
                        .child(glyph(
                            if enabled { "check" } else { "plus" },
                            12.,
                            if enabled { ACCENT } else { FAINT },
                        ))
                        .child(label(sort.label(), 12., if visible { TEXT } else { SOFT }))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.list.toggle(sort);
                            s.list.save(&s.prefs);
                            cx.notify();
                        }))
                }));
        let title = if self.list.fields().len() + 1 > headers.len() {
            "Widen the list for more columns"
        } else {
            "Drag a divider to resize a column"
        };
        panel.child(
            col()
                .w_full()
                .bg(rgb(PANEL))
                .px(px(15.))
                .py(px(9.))
                .gap(px(7.))
                .child(
                    row()
                        .gap(px(8.))
                        .child(bold(title, 12., SOFT).flex_1())
                        .child(
                            label("Reset columns", 12., ACCENT)
                                .id("reset-columns")
                                .debug_selector(|| "reset-columns".into())
                                .cursor_pointer()
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.list.fields = None;
                                    s.list.widths.fill(None);
                                    s.list.resize = None;
                                    s.list.save(&s.prefs);
                                    s.list.save_widths(&s.prefs);
                                    cx.notify();
                                })),
                        )
                        .child(
                            icon_btn("done-columns", "close", "Close", false)
                                .size(px(20.))
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.list.choosing = false;
                                    cx.notify();
                                })),
                        ),
                )
                .child(picker),
        )
    }
}

#[cfg(test)]
mod tests {
    #[cfg(all(feature = "visual-test", debug_assertions))]
    use super::{Cmd, Mode, Modifiers, MouseButton, Path, point, px};
    use super::{List, Sort};

    #[test]
    fn catalog_is_prominent_across_drives_until_columns_are_customized() {
        let mut list = List {
            multi_catalog: true,
            ..List::default()
        };
        assert_eq!(
            list.headers(390.),
            [(Sort::Name, 0.), (Sort::Catalog, 132.)]
        );
        list.toggle(Sort::Catalog);
        assert!(!list.fields().contains(&Sort::Catalog));
        list.multi_catalog = false;
        list.toggle(Sort::Path);
        list.multi_catalog = true;
        assert_eq!(list.fields()[0], Sort::Path);
        assert!(!list.fields().contains(&Sort::Catalog));
    }

    #[test]
    fn narrow_lists_prioritize_the_last_added_column_without_hiding_names() {
        let mut list = List::default();
        assert_eq!(list.headers(300.), [(Sort::Name, 0.)]);
        assert!(list.headers(900.).iter().any(|&(s, _)| s == Sort::Kind));
        list.toggle(Sort::Path);
        assert_eq!(list.headers(410.), [(Sort::Name, 0.), (Sort::Path, 172.)]);
        list.toggle(Sort::Path);
        assert!(!list.headers(1000.).iter().any(|&(s, _)| s == Sort::Path));
    }

    #[cfg(all(feature = "visual-test", debug_assertions))]
    #[gpui::test]
    fn divider_drags_resize_without_sorting_and_reset_restores_defaults(
        cx: &mut gpui::TestAppContext,
    ) {
        let (_home, view, cx) = crate::app::tests::workspace(cx);
        view.update_in(cx, |app, w, cx| app.command(Cmd::Mode(Mode::List), w, cx));
        cx.run_until_parked();
        let origin = cx.debug_bounds("resize-Size").unwrap().center();
        let target = point(origin.x - px(24.), origin.y);
        cx.simulate_mouse_down(origin, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            point(origin.x - px(6.), origin.y),
            MouseButton::Left,
            Modifiers::none(),
        );
        cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("resize-Size").unwrap().center(), target);
        cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert_eq!(s.sort, Sort::Name);
            assert!(s.list.resize.is_none());
            assert_eq!(List::load(&s.prefs).widths[Sort::Size as usize], Some(108));
        });
        for selector in ["list-columns", "reset-columns"] {
            let center = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_click(center, Modifiers::none());
            cx.run_until_parked();
        }
        assert_eq!(cx.debug_bounds("resize-Size").unwrap().center(), origin);
        view.read_with(cx, |s, _| {
            assert!(List::load(&s.prefs).widths.iter().all(Option::is_none));
        });
    }

    #[cfg(all(feature = "visual-test", debug_assertions))]
    #[gpui::test]
    fn list_expands_offline_and_remembers_selected_columns(cx: &mut gpui::TestAppContext) {
        let (home, view, cx) = crate::app::tests::workspace(cx);
        let source = home.0.join("source");
        std::fs::create_dir_all(source.join("album/set")).unwrap();
        std::fs::write(source.join("album/set/file.txt"), b"catalog").unwrap();
        view.update_in(cx, |app, w, cx| app.command(Cmd::Refresh, w, cx));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        std::fs::rename(source, home.0.join("disconnected")).unwrap();
        view.update_in(cx, |app, w, cx| app.command(Cmd::Mode(Mode::List), w, cx));

        let click = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
            cx.run_until_parked();
            let bounds = cx.debug_bounds(selector).expect(selector);
            cx.simulate_click(bounds.center(), Modifiers::none());
        };
        click(cx, "disclose-0");
        view.read_with(cx, |app, _| {
            assert_eq!(app.results.len(), 4);
            assert_eq!(app.current().unwrap().size, 7);
        });
        cx.simulate_keystrokes("down right down");
        view.read_with(cx, |app, _| {
            assert_eq!(app.results.len(), 5);
            assert_eq!(app.current().unwrap().path, Path::new("album/set/file.txt"));
        });
        cx.simulate_keystrokes("left left");
        view.read_with(cx, |app, _| {
            assert_eq!(app.results.len(), 4);
            assert_eq!(app.current().unwrap().path, Path::new("album/set"));
        });
        click(cx, "list-columns");
        click(cx, "column-Path");
        cx.simulate_keystrokes("escape");
        view.read_with(cx, |app, _| {
            assert!(!app.list.choosing);
            assert_eq!(app.list.fields()[0], Sort::Path);
            assert!(!app.desc);
            assert_eq!(List::load(&app.prefs).fields(), app.list.fields());
        });
        view.update_in(cx, |app, w, cx| app.command(Cmd::Mode(Mode::Grid), w, cx));
        view.read_with(cx, |app, _| {
            assert_eq!(app.results.len(), 1);
            assert_eq!(app.current().unwrap().path, Path::new("album/set"));
        });
    }
}
