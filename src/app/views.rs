use super::*;
use opennf::browser::finder_label;

fn label_color(color: u8) -> u32 {
    match color {
        1 => 0x9f9fa4,
        2 => 0x65cd63,
        3 => 0xbe81ed,
        4 => 0x5898fb,
        5 => 0xfbd451,
        6 => 0xfa6366,
        7 => 0xf8a246,
        _ => FAINT,
    }
}

impl Workspace {
    pub(super) fn preview(&self, item: &Item, icon_size: f32) -> Div {
        let (key, _, color) = kind_style(item.kind);
        let base = col()
            .size_full()
            .items_center()
            .justify_center()
            .overflow_hidden();
        // List and column rows keep their compact, single-line glyph.
        if item.kind == Kind::Folder && icon_size > LIST_ICON {
            return base.child(folder::preview(&self.cache, &self.index, item.id, false));
        }
        if let Some(path) = &item.thumbnail {
            return base.child(cache::thumbnail(
                &self.cache,
                path.clone(),
                item.miniature.clone(),
                key,
                icon_size,
                color,
            ));
        }
        let suffix = ext(item);
        base.gap(px(7.)).child(glyph(key, icon_size, color)).when(
            icon_size > 32. && item.kind != Kind::Folder && !suffix.is_empty(),
            |e| e.child(bold(suffix.to_uppercase(), 10.5, color).max_w(relative(0.85))),
        )
    }
}

fn stars(rating: u8) -> Div {
    row()
        .flex_none()
        .gap(px(1.))
        .children((1..=rating).map(|_| glyph("rated", 11., GOLD)))
}
fn meta(key: impl Into<SharedString>, value: impl Into<SharedString>) -> Div {
    let value = value.into();
    row()
        .w_full()
        .items_start()
        .gap(px(8.))
        .py(px(3.))
        .child(label(key, 12., FAINT).w(px(78.)).flex_none())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.))
                .text_color(rgb(0xd4d6df))
                .child(value),
        )
}
const LIST_ICON: f32 = 23.;
const COLUMN_ICON: f32 = 20.;
fn detail_width(compact: bool) -> f32 {
    if compact { 66. } else { 82. }
}

// GPUI also invokes the row builder to measure item 0. The decoration gets
// only the actual viewport, including any deferred keyboard jumps.
struct BrowserDecoration {
    workspace: WeakEntity<Workspace>,
    edge: Pixels,
}

impl UniformListDecoration for BrowserDecoration {
    fn compute(
        &self,
        range: std::ops::Range<usize>,
        bounds: Bounds<Pixels>,
        offset: Point<Pixels>,
        item_height: Pixels,
        count: usize,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let _ = self.workspace.update(cx, |s, cx| {
            let visible = range.start * s.columns..range.end * s.columns;
            s.prepare_previews(visible, offset.y, self.edge, w, cx);
        });
        scrollbar::Bar(self.workspace.clone()).compute(
            range,
            bounds,
            offset,
            item_height,
            count,
            w,
            cx,
        )
    }
}

// A column's child order depends only on its parent, current results and sort.
// Discard it when the query changes, never on a scroll or image completion.
pub(super) struct ChildColumn {
    parent: i64,
    rows: Option<Arc<Vec<usize>>>,
    _task: Option<Task<()>>,
}

impl Workspace {
    fn prepare_previews(
        &self,
        visible: std::ops::Range<usize>,
        offset: Pixels,
        edge: Pixels,
        w: &Window,
        cx: &mut App,
    ) {
        let path_at = |i: usize| {
            let row = *self.results.get(i)?;
            self.index.items[row].thumbnail.as_deref()
        };
        self.cache.update(cx, |cache, cx| {
            cache.look_ahead((visible, self.columns), offset, edge, path_at, w, cx)
        });
    }

    fn prepare_children(&mut self, cx: &mut Cx) {
        let Some(item) = self.current().filter(|i| self.index.container(i)) else {
            self.child_column = None;
            return;
        };
        let parent = item.id;
        if self
            .child_column
            .as_ref()
            .is_some_and(|c| c.parent == parent)
        {
            return;
        }
        let index = self.index.clone();
        let idx = self.results[self.selected];
        let (sort, desc) = (self.sort, self.desc);
        let job = cx.background_spawn(async move {
            let item = &index.items[idx];
            let mut rows = index.children(item.catalog_id, &item.path).to_owned();
            index.sort(&mut rows, sort, desc);
            Arc::new(rows)
        });
        let task = cx.spawn(async move |this, cx| {
            let rows = job.await;
            let _ = this.update(cx, |s, cx| {
                if let Some(col) = s.child_column.as_mut().filter(|c| c.parent == parent) {
                    col.rows = Some(rows);
                    cx.notify();
                }
            });
        });
        self.child_column = Some(ChildColumn {
            parent,
            rows: None,
            _task: Some(task),
        });
    }

    pub(super) fn choose_item(
        &mut self,
        pos: usize,
        event: &ClickEvent,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        self.focus.focus(w, cx);
        let keys = event.modifiers();
        if keys.shift {
            self.extend_selection(pos);
        } else if keys.platform || keys.control {
            self.toggle_selection(pos);
        } else {
            self.step(pos);
            if event.click_count() == 2 && self.query.is_none() {
                self.command(Cmd::Open, w, cx);
            }
        }
        cx.notify();
    }
    fn list_row(
        &self,
        pos: usize,
        headers: &[(Sort, f32)],
        detail: bool,
        cx: &Cx,
    ) -> Stateful<Div> {
        let item = &self.index.items[self.results[pos]];
        let selected = self.is_selected(pos);
        let title = name(item).into_owned();
        let mut body = row()
            .id(("list-row", pos))
            .w_full()
            .px(px(15.))
            .gap(px(10.))
            .h(px(if detail {
                if self.compact { 68. } else { 85. }
            } else if self.compact {
                26.
            } else {
                34.
            }))
            .cursor_pointer()
            .bg(rgb(if selected {
                ACTIVE
            } else if pos.is_multiple_of(2) {
                BASE
            } else {
                0x1b1c21
            }))
            .hover(move |s| s.bg(rgb(if selected { 0x34486b } else { BAR })))
            .map(|e| self.item_events(e, pos, cx));
        if detail {
            let source = self.index.source(item.catalog_id).map_or("", |c| &c.name);
            let mut info = format!(
                "{}   ·   {}   ·   {}",
                item.kind.label(),
                byte_size(item.size),
                date(item.modified, false)
            );
            if let Some(extra) = item.details.lines().next() {
                info.push_str("   ·   ");
                info.push_str(extra);
            }
            body = body
                .child(
                    div()
                        .w(px(detail_width(self.compact)))
                        .h(px(if self.compact { 54. } else { 66. }))
                        .rounded(px(4.))
                        .when(item.kind != Kind::Folder, |e| e.bg(rgb(0x121317)))
                        .overflow_hidden()
                        .flex_none()
                        .child(self.preview(item, 30.)),
                )
                .child(
                    col()
                        .gap(px(4.))
                        .min_w_0()
                        .flex_1()
                        .child(bold(title, 13., TEXT).text_ellipsis_middle())
                        .child(label(info, 12., SOFT))
                        .child(
                            label(
                                format!("{}   /   {}", source, item.path.display()),
                                11.5,
                                FAINT,
                            )
                            .text_ellipsis_start(),
                        ),
                )
                .child(stars(item.rating))
                .when(item.favorite, |e| e.child(glyph("loved", 15., RED)));
        } else {
            for &(sort, size) in headers {
                let mut field = row()
                    .min_w_0()
                    .gap(px(7.))
                    .when(size == 0., |e| e.flex_1())
                    .when(size > 0., |e| e.flex_none().w(px(size)));
                field = match sort {
                    Sort::Name => field
                        .when(self.browsing_folder(), |e| {
                            e.child(self.disclosure(item, pos, cx))
                        })
                        .child(
                            div()
                                .size(px(LIST_ICON))
                                .overflow_hidden()
                                .flex_none()
                                .rounded(px(3.))
                                .child(self.preview(item, 17.)),
                        )
                        .child(
                            label(title.clone(), 12.5, TEXT)
                                .flex_1()
                                .text_ellipsis_middle(),
                        )
                        .when(item.archived, |e| e.child(glyph("archive", 13., GOLD)))
                        .when(item.favorite, |e| e.child(glyph("loved", 13., RED))),
                    Sort::Kind => field.child(label(item.kind.label(), 12., SOFT)),
                    Sort::Size => field.child(label(byte_size(item.size), 12., SOFT)),
                    Sort::Modified | Sort::Created => field.child(label(
                        date(
                            if sort == Sort::Modified {
                                item.modified
                            } else {
                                item.created
                            },
                            false,
                        ),
                        12.,
                        SOFT,
                    )),
                    Sort::Rating => field.child(stars(item.rating)),
                    Sort::Extension => field.child(label(ext(item).into_owned(), 12., SOFT)),
                    Sort::Catalog => field.child(label(
                        self.index
                            .source(item.catalog_id)
                            .map(|c| c.name.clone())
                            .unwrap_or_default(),
                        12.,
                        SOFT,
                    )),
                    Sort::Tags => field.child(label(item.tags.clone(), 12., SOFT)),
                    Sort::Label => field.when(item.finder_color != 0, |e| {
                        e.child(dot(label_color(item.finder_color))).child(label(
                            finder_label(item.finder_color),
                            12.,
                            SOFT,
                        ))
                    }),
                    Sort::Checksum => field.child(
                        label(item.checksum.clone().unwrap_or_default(), 12., SOFT)
                            .text_ellipsis_middle(),
                    ),
                    Sort::Path => field.child(
                        label(item.path.to_string_lossy().into_owned(), 12., SOFT)
                            .text_ellipsis_middle(),
                    ),
                };
                body = body.child(field);
            }
        }
        body
    }

    fn columns(&mut self, cx: &mut Cx) -> AnyElement {
        self.prepare_children(cx);
        let primary = uniform_list(
            "current-column",
            self.results.len(),
            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|pos| {
                        let item = &s.index.items[s.results[pos]];
                        let selected = s.is_selected(pos);
                        row()
                            .id(("col", pos))
                            .px(px(10.))
                            .gap(px(7.))
                            .h(px(32.))
                            .cursor_pointer()
                            .w_full()
                            .when(selected, |e| e.bg(rgb(ACTIVE)))
                            .hover(move |e| e.bg(rgb(if selected { ACTIVE } else { BAR })))
                            .child(
                                div()
                                    .size(px(COLUMN_ICON))
                                    .flex_none()
                                    .child(s.preview(item, 16.)),
                            )
                            .child(
                                label(name(item).into_owned(), 12.5, TEXT)
                                    .flex_1()
                                    .text_ellipsis_middle(),
                            )
                            .when(s.index.container(item), |e| {
                                e.child(glyph("next", 12., SOFT))
                            })
                            .map(|e| s.item_events(e, pos, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .with_decoration(BrowserDecoration {
            workspace: cx.weak_entity(),
            edge: px(COLUMN_ICON),
        })
        .h_full()
        .w(relative(0.48));
        let primary = self.motion.primary(primary, &self.scroll);
        let item = self.current().unwrap();
        let second = if self.index.container(item) {
            let folder = Scope::Folder(item.catalog_id, item.path.clone());
            let children = self.child_column.as_ref().and_then(|c| c.rows.clone());
            let loading = children.is_none();
            let children = children.unwrap_or_default();
            if children.is_empty() {
                col()
                    .size_full()
                    .justify_center()
                    .items_center()
                    .child(label(
                        if loading {
                            "Loading folder…"
                        } else {
                            "No indexed children"
                        },
                        12.,
                        FAINT,
                    ))
                    .into_any_element()
            } else {
                let list = uniform_list(
                    ("contents", item.id as usize),
                    children.len(),
                    cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|n| {
                                let idx = children[n];
                                let i = &s.index.items[idx];
                                let scope = folder.clone();
                                row()
                                    .id(("sub", n))
                                    .px(px(10.))
                                    .gap(px(7.))
                                    .h(px(32.))
                                    .cursor_pointer()
                                    .w_full()
                                    .hover(|e| e.bg(rgb(BAR)))
                                    .child(
                                        div()
                                            .size(px(COLUMN_ICON))
                                            .flex_none()
                                            .child(s.preview(i, 16.)),
                                    )
                                    .child(
                                        label(name(i).into_owned(), 12.5, TEXT)
                                            .flex_1()
                                            .text_ellipsis_middle(),
                                    )
                                    .when(s.index.container(i), |e| {
                                        e.child(glyph("next", 12., SOFT))
                                    })
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.pending_child = Some(s.index.items[idx].id);
                                        s.command(Cmd::Scope(scope.clone()), w, cx);
                                    }))
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .size_full();
                self.motion.secondary(list, item.id)
            }
        } else {
            col()
                .p(px(16.))
                .gap(px(12.))
                .size_full()
                .justify_center()
                .items_center()
                .child(
                    div()
                        .w_full()
                        .h(px(190.))
                        .child(self.photo_preview(item, Some(48.))),
                )
                .child(
                    bold(name(item).into_owned(), 13., TEXT)
                        .max_w_full()
                        .text_ellipsis_middle(),
                )
                .child(label(
                    format!("{}  ·  {}", item.kind.label(), byte_size(item.size)),
                    12.,
                    SOFT,
                ))
                .into_any_element()
        };
        row()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(primary)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .border_l_1()
                    .border_color(rgb(LINE))
                    .child(second),
            )
            .into_any_element()
    }

    fn gallery(&mut self, width: f32, w: &Window, cx: &mut Cx) -> AnyElement {
        // Position only the visible thumbnails inside a full-width scroll track.
        // Moving the strip does not change the preview or the selection.
        const STEP: f32 = 92.;
        const THUMB_WIDTH: f32 = 86.;
        let total = STEP * self.results.len() as f32 + 24.;
        let inset = 15. + (width - total).max(0.) / 2.;
        let limit = (total - width).max(0.);
        let mut left = f32::from(-self.filmstrip.offset().x).clamp(0., limit);
        if std::mem::take(&mut self.reveal_thumbnail) {
            let start = self.selected as f32 * STEP;
            left = left
                .min(start)
                .max(start + STEP + 24. - width)
                .clamp(0., limit);
        }
        self.filmstrip.set_offset(point(px(-left), px(0.)));
        // The strip builds an extra item at either edge. Use the actual
        // visible interval to avoid skipping those neighbors during prefetch.
        let visible = ((left - inset) / STEP).floor() as usize
            ..((left + width - inset) / STEP).ceil() as usize;
        self.prepare_previews(visible, px(-left), px(THUMB_WIDTH - 4.), w, cx);
        let start = ((left / STEP).floor() as usize).saturating_sub(1);
        let end = (((left + width) / STEP).ceil() as usize + 1).min(self.results.len());
        let mut track = div()
            .flex_none()
            .relative()
            .w(px(total.max(width)))
            .h_full();
        for pos in start..end {
            let thumb = &self.index.items[self.results[pos]];
            track = track.child(
                row()
                    .id(("film", pos))
                    .absolute()
                    .top(px(14.))
                    .left(px(inset + STEP * pos as f32))
                    .h(px(66.))
                    .w(px(THUMB_WIDTH))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .overflow_hidden()
                    .map(|e| {
                        if thumb.kind == Kind::Folder {
                            e.p(px(2.)).hover(|e| e.bg(rgb(BAR))).child(folder::preview(
                                &self.cache,
                                &self.index,
                                thumb.id,
                                self.is_selected(pos),
                            ))
                        } else {
                            e.border_2()
                                .border_color(rgb(if self.is_selected(pos) {
                                    ACCENT
                                } else {
                                    LINE
                                }))
                                .bg(rgb(0x131418))
                                .hover(|e| e.border_color(rgb(SOFT)))
                                .child(self.preview(thumb, 25.))
                        }
                    })
                    .map(|e| self.item_events(e, pos, cx)),
            );
        }
        let strip = row()
            .id("filmstrip")
            .h(px(94.))
            .w_full()
            .flex_none()
            .bg(rgb(PANEL))
            .border_t_1()
            .border_color(rgb(LINE))
            .overflow_x_scroll()
            .track_scroll(&self.filmstrip)
            .child(track);
        let item = self.current().unwrap();
        let photo = self.presentable(item);
        let panel = col()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(rgb(0x121317))
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .p(px(12.))
                    .gap(px(8.))
                    .child(
                        icon_btn("previous", "prev", "Previous", false)
                            .on_click(click(Cmd::Step(-1), cx)),
                    )
                    .child(
                        div()
                            .id("gallery-preview")
                            .debug_selector(|| "gallery-preview".into())
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .when(photo, |v| {
                                v.on_click(cx.listener(|s, e: &ClickEvent, w, cx| {
                                    if e.click_count() == 2 {
                                        s.command(Cmd::FullScreenGallery, w, cx);
                                    }
                                }))
                            })
                            .child(self.photo_preview(item, Some(76.))),
                    )
                    .child(
                        icon_btn("next-item", "next", "Next", false)
                            .on_click(click(Cmd::Step(1), cx)),
                    ),
            )
            .child(
                row()
                    .relative()
                    .w_full()
                    .justify_center()
                    .gap(px(14.))
                    .h(px(46.))
                    .px(px(48.))
                    .flex_none()
                    .child(
                        label(name(item).into_owned(), 13., TEXT)
                            .min_w_0()
                            .max_w(relative(0.7))
                            .text_ellipsis_middle(),
                    )
                    .child(
                        label(
                            format!("{} / {}", self.selected + 1, self.results.len()),
                            12.,
                            FAINT,
                        )
                        .flex_none(),
                    )
                    .when(photo, |v| {
                        v.child(
                            icon_btn(
                                "present-photo",
                                "fullscreen",
                                if cfg!(target_os = "macos") {
                                    "Full Screen Gallery (⌘ Return) · Esc to exit"
                                } else {
                                    "Full Screen Gallery (Ctrl+Enter) · Esc to exit"
                                },
                                false,
                            )
                            .absolute()
                            .right(px(12.))
                            .top(px(8.5))
                            .aria_label("Full Screen Gallery")
                            .debug_selector(|| "present-photo".into())
                            .on_click(click(Cmd::FullScreenGallery, cx)),
                        )
                    }),
            )
            .child(strip);
        self.motion.gallery(panel, &self.filmstrip)
    }

    pub(super) fn content(&mut self, width: f32, w: &Window, cx: &mut Cx) -> AnyElement {
        let columns = if self.mode == Mode::Grid {
            ((width - 20.) / (118. + self.zoom as f32 * 29.))
                .floor()
                .max(1.) as usize
        } else {
            1
        };
        if self.columns != columns {
            self.columns = columns;
            self.ensure_visible();
        }
        match self.mode {
            Mode::Columns => self.columns(cx),
            Mode::Gallery => self.gallery(width, w, cx),
            Mode::Grid => {
                let tile_width = ((width - 20.) / columns as f32).floor() - 6.;
                let height = (tile_width * 0.71).floor();
                let list = uniform_list(
                    "grid-items",
                    self.results.len().div_ceil(columns),
                    cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|n| {
                                let start = n * columns;
                                row()
                                    .w_full()
                                    .px(px(10.))
                                    .gap(px(6.))
                                    .h(px(height + if s.grid_info { 62. } else { 45. }))
                                    .children(
                                        (start..(start + columns).min(s.results.len()))
                                            .map(|pos| s.tile(pos, tile_width, height, cx)),
                                    )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_1()
                .min_h_0()
                .w_full()
                .with_decoration(BrowserDecoration {
                    workspace: cx.weak_entity(),
                    // Tile padding (4) and preview inset (2) on each side.
                    edge: px(tile_width - 12.),
                });
                self.motion.primary(list, &self.scroll)
            }
            Mode::List | Mode::Details => {
                let detail = self.mode == Mode::Details;
                let mut base = col().flex_1().min_h_0().w_full();
                let headers = if detail {
                    Vec::new()
                } else {
                    self.list.headers(width)
                };
                if !detail {
                    base = base.child(self.list_header(&headers, width, cx));
                }
                let list = uniform_list(
                    if detail {
                        "detailed-items"
                    } else {
                        "list-items"
                    },
                    self.results.len(),
                    cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|pos| s.list_row(pos, &headers, detail, cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_1()
                .min_h_0()
                .w_full()
                .with_decoration(BrowserDecoration {
                    workspace: cx.weak_entity(),
                    edge: px(if detail {
                        detail_width(self.compact)
                    } else {
                        LIST_ICON
                    }),
                });
                base.child(self.motion.primary(list, &self.scroll))
                    .into_any_element()
            }
        }
    }

    fn selection_panel(&self, cx: &Cx) -> Div {
        let mut ratings = row().gap(px(3.));
        for i in 1..=5u8 {
            ratings = ratings.child(
                icon_btn(
                    ("batch-rate", i as usize),
                    "star",
                    format!("Rate selection {i}"),
                    false,
                )
                .on_click(click(Cmd::Rate(i), cx)),
            );
        }
        // Keep this preview independent of selection size, including Select All.
        let count = self.selection_count();
        let mut positions: Vec<_> = self
            .selection
            .as_ref()
            .unwrap()
            .positions()
            .take(4)
            .collect();
        positions.sort_unstable();
        let thumb = |pos: usize| {
            let item = &self.index.items[self.results[pos]];
            div()
                .rounded(px(5.))
                .when(item.kind != Kind::Folder, |e| e.bg(rgb(0x15161a)))
                .flex_1()
                .h_full()
                .min_w_0()
                .overflow_hidden()
                .child(self.preview(item, 27.))
        };
        let mut thumbs = col().gap(px(4.)).w_full().flex_none();
        for pair in positions.chunks(2) {
            let mut cells = row()
                .h(px(77.))
                .gap(px(4.))
                .w_full()
                .children(pair.iter().copied().map(thumb));
            if pair.len() == 1 {
                cells = cells.child(div().flex_1());
            }
            thumbs = thumbs.child(cells);
        }
        let description = if count > 4 {
            format!("Showing 4 of {count} selected items")
        } else {
            "Apply to the entire selection".into()
        };
        let mut body = col()
            .id("many-items")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .p(px(15.))
            .gap(px(14.))
            .child(thumbs)
            .child(bold(
                format!("{} items selected", self.selection_count()),
                16.,
                TEXT,
            ))
            .child(label(description, 12., SOFT))
            .child(
                ratings.child(
                    icon_btn("batch-clear", "close", "Clear ratings", false)
                        .on_click(click(Cmd::Rate(0), cx)),
                ),
            )
            .child(line());
        for (id, title, icon, cmd) in [
            (
                "batch-organize",
                "Add to Collection…",
                "collection",
                Cmd::Organize,
            ),
            ("batch-edit", "Edit Tags…", "tag", Cmd::Edit),
            ("batch-fav", "Toggle Favorites", "heart", Cmd::Favorite),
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
                    .flex_none()
                    .w_full()
                    .justify_start()
                    .on_click(click(cmd, cx)),
            );
        }
        if let Scope::Collection(id) = self.loc.scope {
            body = body.child(
                button("remove-members", "Remove from Collection", "minus", false)
                    .flex_none()
                    .w_full()
                    .justify_start()
                    .on_click(click(Cmd::Membership(id, false), cx)),
            );
        }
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
                    .px(px(15.))
                    .flex_none()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(bold("Selection", 13., TEXT))
                    .child(
                        icon_btn("hide-info", "close", "Hide inspector", false)
                            .size(px(23.))
                            .on_click(click(Cmd::Inspector, cx)),
                    ),
            )
            .child(self.motion.inspector(body, -1))
            .child(
                row().p(px(12.)).child(
                    button("collapse-selection", "Keep Current Item", "minus", false)
                        .flex_1()
                        .on_click(click(Cmd::ClearSelection, cx)),
                ),
            )
    }

    pub(super) fn inspector(&self, cx: &Cx) -> Div {
        if self.selection_count() > 1 {
            return self.selection_panel(cx);
        }
        let item = self.current().unwrap();
        let source = self.index.source(item.catalog_id).unwrap();
        let online = self.index.online.contains(&source.id);
        let folder = self.index.container(item);
        let mut ratings = row().gap(px(2.));
        for n in 1..=5u8 {
            ratings = ratings.child(
                row()
                    .id(("rating", n as usize))
                    .size(px(21.))
                    .rounded(px(4.))
                    .justify_center()
                    .cursor_pointer()
                    .hover(|e| e.bg(rgb(0x424450)))
                    .child(if n <= item.rating {
                        glyph("rated", 16., GOLD)
                    } else {
                        glyph("star", 16., FAINT)
                    })
                    .on_click(click(Cmd::Rate(if n == item.rating { 0 } else { n }), cx)),
            );
        }
        let mut content = col()
            .id(("item-info", item.id as usize))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(15.))
            .py(px(14.))
            .gap(px(11.));
        if self.mode != Mode::Gallery {
            content = content.child(
                div()
                    .id("preview")
                    .flex_none()
                    .w_full()
                    .h(px(160.))
                    .when(item.kind != Kind::Folder, |e| e.bg(rgb(0x15161a)))
                    .rounded(px(6.))
                    .overflow_hidden()
                    .cursor_pointer()
                    .child(self.photo_preview(item, Some(48.)))
                    .on_click(click(Cmd::Mode(Mode::Gallery), cx)),
            );
        }
        content = content
            .child(
                bold(name(item).into_owned(), 14., TEXT)
                    .flex_none()
                    .text_ellipsis_middle(),
            )
            .child(
                row().justify_between().flex_none().child(ratings).child(
                    row()
                        .id("favorite")
                        .cursor_pointer()
                        .rounded(px(5.))
                        .size(px(26.))
                        .justify_center()
                        .hover(|e| e.bg(rgb(LINE)))
                        .child(if item.favorite {
                            glyph("loved", 17., RED)
                        } else {
                            glyph("heart", 17., SOFT)
                        })
                        .on_click(click(Cmd::Favorite, cx)),
                ),
            )
            .child(line());
        let mut general = col()
            .flex_none()
            .gap(px(2.))
            .child(bold("File information", 12.5, TEXT).mb(px(3.)))
            .child(meta(
                "Kind",
                if !ext(item).is_empty() && item.kind != Kind::Folder {
                    format!("{}  ·  {}", item.kind.label(), ext(item).to_uppercase())
                } else {
                    item.kind.label().to_string()
                },
            ))
            .child(meta(
                "Size",
                if item.kind == Kind::Folder {
                    format!(
                        "{}  ·  {}",
                        byte_size(item.size),
                        item_count(self.index.children(item.catalog_id, &item.path).len())
                    )
                } else {
                    byte_size(item.size)
                },
            ))
            .child(meta("Modified", date(item.modified, true)))
            .child(meta("Created", date(item.created, true)));
        if item.archived {
            general = general.child(meta("Storage", "Inside archive"));
        }
        if let Some(hash) = &item.checksum {
            let checksum = hash.clone();
            general = general.child(
                row()
                    .gap(px(8.))
                    .child(label("SHA-256", 12., FAINT).w(px(78.)).flex_none())
                    .child(
                        label(hash.clone(), 12., SOFT)
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis_middle(),
                    )
                    .child(
                        icon_btn("copy-sha256", "copy", "Copy SHA-256", false)
                            .debug_selector(|| "copy-sha256".into())
                            .role(Role::Button)
                            .aria_label("Copy SHA-256")
                            .size(px(22.))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(checksum.clone()));
                                s.flash("SHA-256 copied", cx);
                            })),
                    ),
            );
            if self.index.verified.contains(&self.results[self.selected]) {
                general = general.child(
                    row()
                        .gap(px(8.))
                        .child(label("Duplicates", 12., FAINT).w(px(78.)).flex_none())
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
        if !item.archived
            && (cfg!(target_os = "macos") || !item.finder_tags.is_empty() || item.finder_color != 0)
        {
            let mut finder = row()
                .gap(px(8.))
                .child(label("Finder label", 12., FAINT).w(px(78.)).flex_none())
                .when(item.finder_color != 0, |e| {
                    e.child(dot(label_color(item.finder_color)))
                })
                .child(label(finder_label(item.finder_color), 12., SOFT).flex_1());
            if cfg!(target_os = "macos") && online {
                finder = finder.child(
                    icon_btn("edit-finder", "edit", "Edit Finder tags and color", false)
                        .role(Role::Button)
                        .aria_label("Edit Finder tags and color")
                        .size(px(22.))
                        .on_click(click(Cmd::FinderTags, cx)),
                );
            }
            general = general.child(finder);
            if !item.finder_tags.is_empty() {
                general = general.child(meta("Finder tags", item.finder_tags.clone()));
            }
        }
        for line in item.details.lines() {
            if let Some((k, v)) = line.split_once(": ") {
                general = general.child(meta(k.to_string(), v.to_string()));
            } else {
                general = general.child(
                    div()
                        .text_color(rgb(SOFT))
                        .text_size(px(12.))
                        .child(line.to_string()),
                );
            }
        }
        content = content.child(general).child(line()).child(
            row()
                .flex_none()
                .justify_between()
                .child(bold("Tags & notes", 12.5, TEXT))
                .child(
                    icon_btn("edit", "edit", "Edit tags and note", false)
                        .debug_selector(|| "edit-annotation".into())
                        .size(px(22.))
                        .on_click(click(Cmd::Edit, cx)),
                ),
        );
        if item.tags.is_empty() && item.note.is_empty() {
            content = content.child(
                label("Add tags or a note…", 12., FAINT)
                    .id("empty-note")
                    .cursor_pointer()
                    .flex_none()
                    .hover(|s| s.text_color(rgb(ACCENT)))
                    .on_click(click(Cmd::Edit, cx)),
            );
        } else {
            if !item.tags.is_empty() {
                content = content.child(row().flex_wrap().flex_none().gap(px(5.)).children(
                    tags(&item.tags).enumerate().map(|(n, t)| {
                        label(t.to_string(), 11.5, ACCENT)
                            .id(("tag", n))
                            .max_w_full()
                            .bg(rgb(ACTIVE))
                            .rounded(px(4.))
                            .px(px(6.))
                            .py(px(3.))
                            .cursor_pointer()
                            .on_click(click(Cmd::Scope(Scope::Tag(t.to_string())), cx))
                    }),
                ));
            }
            if !item.note.is_empty() {
                content = content.child(
                    div()
                        .text_size(px(12.))
                        .flex_none()
                        .text_color(rgb(SOFT))
                        .child(item.note.clone()),
                );
            }
        }
        content = content.child(
            row()
                .id("organize")
                .debug_selector(|| "organize".into())
                .gap(px(7.))
                .py(px(4.))
                .cursor_pointer()
                .flex_none()
                .child(glyph("collection", 15., ACCENT))
                .child(label("Add to collection…", 12., ACCENT))
                .on_click(click(Cmd::Organize, cx)),
        );
        let path = shell_path(source.root.join(&item.path))
            .to_string_lossy()
            .into_owned();
        content = content
            .child(line())
            .child(
                row()
                    .gap(px(7.))
                    .flex_none()
                    .child(dot(if online { GOOD } else { FAINT }))
                    .child(bold(source.name.clone(), 12., TEXT).flex_1())
                    .child(label(
                        if online { "Online" } else { "Offline" },
                        11.5,
                        FAINT,
                    ))
                    .child(
                        icon_btn("copy-path", "copy", "Copy full path", false)
                            .size(px(22.))
                            .on_click(click(Cmd::Copy, cx)),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .text_size(px(12.))
                    .text_color(rgb(SOFT))
                    .child(path),
            );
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
                    .flex_none()
                    .px(px(15.))
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(bold("Inspector", 13., TEXT))
                    .child(
                        icon_btn("hide-info", "close", "Hide inspector", false)
                            .size(px(23.))
                            .on_click(click(Cmd::Inspector, cx)),
                    ),
            )
            .child(self.motion.inspector(content, item.id))
            .child(
                row()
                    .p(px(13.))
                    .gap(px(9.))
                    .flex_none()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(
                        button("reveal", "Reveal", "folder", false)
                            .flex_1()
                            .when(!online || item.archived, |e| {
                                e.opacity(0.4).cursor_default()
                            })
                            .when(online && !item.archived, |e| {
                                e.on_click(click(Cmd::Reveal, cx))
                            }),
                    )
                    .child(
                        button(
                            "open",
                            if folder { "Browse" } else { "Open" },
                            if folder { "next" } else { "open" },
                            false,
                        )
                        .flex_1()
                        .when(!folder && (!online || item.archived), |e| {
                            e.opacity(0.4).cursor_default()
                        })
                        .when(folder || online && !item.archived, |e| {
                            e.on_click(click(Cmd::Open, cx))
                        }),
                    ),
            )
    }
}

fn item_count(n: usize) -> String {
    format!("{n} item{}", if n == 1 { "" } else { "s" })
}

#[cfg(all(test, feature = "visual-test", debug_assertions))]
mod tests {
    use super::{Cmd, Modifiers, ScanOptions, Scope};

    #[gpui::test]
    fn inspector_finds_matching_checksums_across_catalogs(cx: &mut gpui::TestAppContext) {
        let (home, view, cx) = crate::app::tests::workspace(cx);
        let backup = home.0.join("backup");
        std::fs::create_dir(&backup).unwrap();
        std::fs::write(backup.join("renamed.txt"), b"one").unwrap();
        std::fs::write(backup.join("other.txt"), b"two").unwrap();
        view.update(cx, |app, cx| {
            app.scan(
                vec![home.0.join("source"), backup],
                ScanOptions {
                    checksums: true,
                    ..Default::default()
                },
                cx,
            );
        });
        cx.run_until_parked();
        view.update_in(cx, |app, w, cx| {
            app.command(Cmd::Scope(Scope::VerifiedCopies), w, cx)
        });
        cx.run_until_parked();
        let hash = view.read_with(cx, |s, _| {
            assert_eq!(s.results.len(), 4);
            s.current().unwrap().checksum.clone().unwrap()
        });
        for control in ["copy-sha256", "show-verified-copies"] {
            let center = cx.debug_bounds(control).expect(control).center();
            cx.simulate_click(center, Modifiers::none());
            cx.run_until_parked();
        }
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), hash);
        view.read_with(cx, |s, _| {
            assert_eq!(s.loc.search, format!("hash:{hash}"));
            assert_eq!(s.loc.scope, Scope::All);
            assert_eq!(s.results.len(), 2);
            assert_ne!(
                s.index.items[s.results[0]].catalog_id,
                s.index.items[s.results[1]].catalog_id
            );
        });
    }
}
