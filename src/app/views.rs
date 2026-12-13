use super::*;

fn preview(item: &Item, icon_size: f32) -> Div {
    let (key, _, color) = kind_style(item.kind);
    let base = col()
        .size_full()
        .items_center()
        .justify_center()
        .overflow_hidden();
    if let Some(path) = &item.thumbnail {
        return base.child(
            img(path.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .with_fallback(move || glyph(key, icon_size, color).into_any_element()),
        );
    }
    let suffix = ext(item);
    base.gap(px(7.)).child(glyph(key, icon_size, color)).when(
        icon_size > 32. && item.kind != Kind::Folder && !suffix.is_empty(),
        |e| e.child(bold(suffix.to_uppercase(), 10.5, color).max_w(relative(0.85))),
    )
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
fn headers(width: f32) -> Vec<(Sort, f32)> {
    let mut fields = vec![(Sort::Name, 0.)];
    if width >= 570. {
        fields.push((Sort::Kind, 95.));
    }
    fields.push((Sort::Size, 83.));
    if width >= 440. {
        fields.push((Sort::Modified, 120.));
    }
    if width >= 700. {
        fields.push((Sort::Rating, 84.));
    }
    if width >= 875. {
        fields.push((Sort::Created, 118.));
    }
    fields
}

impl Workspace {
    fn choose_item(&mut self, pos: usize, event: &ClickEvent, w: &mut Window, cx: &mut Cx) {
        self.focus.focus(w, cx);
        self.step(pos);
        if event.click_count() == 2 {
            self.open(false, cx);
        }
        cx.notify();
    }
    fn tile(&self, pos: usize, width: f32, height: f32, cx: &Cx) -> Stateful<Div> {
        let item = &self.index.items[self.results[pos]];
        let selected = self.selected == pos;
        let caption = if self.index.container(item) {
            item_count(self.index.children(item.catalog_id, &item.path).len())
        } else {
            byte_size(item.size)
        };
        let mut thumb = div()
            .relative()
            .w_full()
            .h(px(height))
            .flex_none()
            .rounded(px(6.))
            .overflow_hidden()
            .bg(rgb(0x121317))
            .border_2()
            .border_color(rgb(if selected { 0x81a6ff } else { 0x27282e }))
            .child(preview(item, (height * 0.38).min(52.)));
        if item.favorite {
            thumb = thumb.child(
                row()
                    .absolute()
                    .right(px(6.))
                    .top(px(6.))
                    .size(px(22.))
                    .rounded_full()
                    .bg(rgba(0x15161ccd))
                    .justify_center()
                    .child(glyph("loved", 13., RED)),
            );
        }
        if item.rating > 0 {
            thumb = thumb.child(
                row()
                    .absolute()
                    .left(px(5.))
                    .bottom(px(5.))
                    .rounded(px(4.))
                    .px(px(4.))
                    .py(px(3.))
                    .bg(rgba(0x111215cd))
                    .child(stars(item.rating)),
            );
        }
        col()
            .id(("tile", pos))
            .w(px(width))
            .flex_none()
            .gap(px(5.))
            .rounded(px(7.))
            .p(px(4.))
            .cursor_pointer()
            .when(selected, |e| e.bg(rgb(0x273652)))
            .hover(move |e| e.bg(rgb(if selected { ACTIVE } else { BAR })))
            .child(thumb)
            .child(
                label(
                    name(item).into_owned(),
                    12.5,
                    if selected { 0xffffff } else { TEXT },
                )
                .text_ellipsis_middle()
                .px(px(3.)),
            )
            .child(
                row()
                    .px(px(3.))
                    .pb(px(3.))
                    .justify_between()
                    .child(label(caption, 11., if selected { 0xadc3ee } else { FAINT }))
                    .when(item.archived, |e| e.child(glyph("archive", 13., GOLD)))
                    .when(!item.archived, |e| {
                        e.child(label(item.kind.label(), 11., FAINT))
                    }),
            )
            .on_click(cx.listener(move |s, event, w, cx| s.choose_item(pos, event, w, cx)))
    }

    fn list_row(&self, pos: usize, width: f32, detail: bool, cx: &Cx) -> Stateful<Div> {
        let item = &self.index.items[self.results[pos]];
        let selected = self.selected == pos;
        let title = name(item).into_owned();
        let mut body = row()
            .id(("list-row", pos))
            .w_full()
            .px(px(15.))
            .gap(px(10.))
            .h(px(if detail { 85. } else { 34. }))
            .cursor_pointer()
            .bg(rgb(if selected {
                ACTIVE
            } else if pos.is_multiple_of(2) {
                BASE
            } else {
                0x1b1c21
            }))
            .hover(move |s| s.bg(rgb(if selected { 0x34486b } else { BAR })))
            .on_click(cx.listener(move |s, event, w, cx| s.choose_item(pos, event, w, cx)));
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
                        .w(px(82.))
                        .h(px(66.))
                        .rounded(px(4.))
                        .bg(rgb(0x121317))
                        .overflow_hidden()
                        .flex_none()
                        .child(preview(item, 30.)),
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
            for (sort, size) in headers(width) {
                let mut field = row()
                    .min_w_0()
                    .gap(px(7.))
                    .when(size == 0., |e| e.flex_1())
                    .when(size > 0., |e| e.flex_none().w(px(size)));
                field = match sort {
                    Sort::Name => field
                        .child(
                            div()
                                .size(px(23.))
                                .overflow_hidden()
                                .flex_none()
                                .rounded(px(3.))
                                .child(preview(item, 17.)),
                        )
                        .child(
                            label(title.clone(), 12.5, TEXT)
                                .flex_1()
                                .text_ellipsis_middle(),
                        )
                        .when(item.archived, |e| e.child(glyph("archive", 13., GOLD)))
                        .when(item.favorite, |e| e.child(glyph("loved", 13., RED))),
                    Sort::Kind => field.child(label(item.kind.label(), 12., SOFT)),
                    Sort::Size => field.child(label(
                        if item.kind == Kind::Folder {
                            "—".to_string()
                        } else {
                            byte_size(item.size)
                        },
                        12.,
                        SOFT,
                    )),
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
                    _ => field,
                };
                body = body.child(field);
            }
        }
        body
    }

    fn columns(&self, cx: &Cx) -> AnyElement {
        let primary =
            uniform_list(
                "current-column",
                self.results.len(),
                cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|pos| {
                            let item = &s.index.items[s.results[pos]];
                            let selected = s.selected == pos;
                            row()
                                .id(("col", pos))
                                .px(px(10.))
                                .gap(px(7.))
                                .h(px(32.))
                                .cursor_pointer()
                                .w_full()
                                .when(selected, |e| e.bg(rgb(ACTIVE)))
                                .hover(move |e| e.bg(rgb(if selected { ACTIVE } else { BAR })))
                                .child(div().size(px(20.)).flex_none().child(preview(item, 16.)))
                                .child(
                                    label(name(item).into_owned(), 12.5, TEXT)
                                        .flex_1()
                                        .text_ellipsis_middle(),
                                )
                                .when(s.index.container(item), |e| {
                                    e.child(glyph("next", 12., SOFT))
                                })
                                .on_click(cx.listener(move |s, event, w, cx| {
                                    s.choose_item(pos, event, w, cx)
                                }))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .with_decoration(scrollbar::Bar(cx.weak_entity()))
            .track_scroll(&self.scroll)
            .h_full()
            .w(relative(0.48));
        let item = self.current().unwrap();
        let second = if self.index.container(item) {
            let folder = Scope::Folder(item.catalog_id, item.path.clone());
            let mut children = self.index.children(item.catalog_id, &item.path).to_owned();
            self.index.sort(&mut children, self.sort, self.desc);
            if children.is_empty() {
                col()
                    .size_full()
                    .justify_center()
                    .items_center()
                    .child(label("No indexed children", 12., FAINT))
                    .into_any_element()
            } else {
                uniform_list(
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
                                    .child(div().size(px(20.)).flex_none().child(preview(i, 16.)))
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
                .size_full()
                .into_any_element()
            }
        } else {
            col()
                .p(px(16.))
                .gap(px(12.))
                .size_full()
                .justify_center()
                .items_center()
                .child(div().w_full().h(px(190.)).child(preview(item, 48.)))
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

    fn gallery(&self, width: f32, cx: &Cx) -> AnyElement {
        let item = self.current().unwrap();
        let num = (((width - 30.) / 92.).floor() as usize)
            .max(1)
            .min(self.results.len());
        let start = self
            .selected
            .saturating_sub(num / 2)
            .min(self.results.len() - num);
        let mut strip = row()
            .h(px(94.))
            .w_full()
            .flex_none()
            .justify_center()
            .gap(px(6.))
            .bg(rgb(PANEL))
            .border_t_1()
            .border_color(rgb(LINE));
        for pos in start..start + num {
            let thumb = &self.index.items[self.results[pos]];
            strip = strip.child(
                row()
                    .id(("film", pos))
                    .h(px(66.))
                    .w(px(86.))
                    .rounded(px(5.))
                    .border_2()
                    .border_color(rgb(if pos == self.selected { ACCENT } else { LINE }))
                    .cursor_pointer()
                    .overflow_hidden()
                    .bg(rgb(0x131418))
                    .hover(|e| e.border_color(rgb(SOFT)))
                    .child(preview(thumb, 25.))
                    .on_click(cx.listener(move |s, event, w, cx| s.choose_item(pos, event, w, cx))),
            );
        }
        col()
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
                    .child(div().flex_1().min_w_0().h_full().child(preview(item, 76.)))
                    .child(
                        icon_btn("next-item", "next", "Next", false)
                            .on_click(click(Cmd::Step(1), cx)),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .justify_center()
                    .gap(px(14.))
                    .h(px(46.))
                    .flex_none()
                    .child(
                        label(name(item).into_owned(), 13., TEXT)
                            .max_w(relative(0.7))
                            .text_ellipsis_middle(),
                    )
                    .child(label(
                        format!("{} / {}", self.selected + 1, self.results.len()),
                        12.,
                        FAINT,
                    )),
            )
            .child(strip)
            .into_any_element()
    }

    pub(super) fn content(&mut self, width: f32, cx: &mut Cx) -> AnyElement {
        let columns = if self.mode == Mode::Grid {
            ((width - 20.) / (118. + self.zoom as f32 * 29.))
                .floor()
                .max(1.) as usize
        } else {
            1
        };
        if self.columns != columns {
            self.columns = columns;
            self.step(self.selected);
        }
        match self.mode {
            Mode::Columns => self.columns(cx),
            Mode::Gallery => self.gallery(width, cx),
            Mode::Grid => {
                let tile_width = ((width - 20.) / columns as f32).floor() - 6.;
                let height = (tile_width * 0.71).floor();
                uniform_list(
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
                                    .h(px(height + 69.))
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
                .with_decoration(scrollbar::Bar(cx.weak_entity()))
                .track_scroll(&self.scroll)
                .into_any_element()
            }
            Mode::List | Mode::Details => {
                let detail = self.mode == Mode::Details;
                let mut base = col().flex_1().min_h_0().w_full();
                if !detail {
                    let mut header = row()
                        .flex_none()
                        .w_full()
                        .h(px(30.))
                        .px(px(15.))
                        .gap(px(10.))
                        .bg(rgb(0x24252a))
                        .border_b_1()
                        .border_color(rgb(LINE));
                    for (sort, w) in headers(width) {
                        let active = sort == self.sort;
                        header = header.child(
                            row()
                                .id(sort.label())
                                .cursor_pointer()
                                .h_full()
                                .gap(px(5.))
                                .when(w == 0., |e| e.flex_1())
                                .when(w > 0., |e| e.w(px(w)).flex_none())
                                .child(bold(sort.label(), 11.5, if active { ACCENT } else { SOFT }))
                                .when(active, |e| {
                                    e.child(glyph(
                                        if self.desc { "down" } else { "up" },
                                        11.,
                                        ACCENT,
                                    ))
                                })
                                .on_click(click(Cmd::Sort(sort), cx)),
                        );
                    }
                    base = base.child(header);
                }
                base.child(
                    uniform_list(
                        if detail {
                            "detailed-items"
                        } else {
                            "list-items"
                        },
                        self.results.len(),
                        cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|pos| s.list_row(pos, width, detail, cx))
                                .collect::<Vec<_>>()
                        }),
                    )
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .with_decoration(scrollbar::Bar(cx.weak_entity()))
                    .track_scroll(&self.scroll),
                )
                .into_any_element()
            }
        }
    }

    pub(super) fn inspector(&self, cx: &Cx) -> Div {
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
                    .bg(rgb(0x15161a))
                    .rounded(px(6.))
                    .overflow_hidden()
                    .cursor_pointer()
                    .child(preview(item, 48.))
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
                    item_count(self.index.children(item.catalog_id, &item.path).len())
                } else {
                    byte_size(item.size)
                },
            ))
            .child(meta("Modified", date(item.modified, true)))
            .child(meta("Created", date(item.created, true)));
        if item.archived {
            general = general.child(meta("Storage", "Inside ZIP archive"));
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
        let path = source.root.join(&item.path).to_string_lossy().into_owned();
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
            .child(content)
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
