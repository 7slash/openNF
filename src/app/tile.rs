//! A fixed-size tile keeps native GPUI hit testing and hover handling. All
//! contents are painted in one pass, so list measurement never shapes text,
//! builds badge subtrees, or loads files for cells outside the viewport.
use super::*;

struct Painter<'a> {
    w: &'a mut Window,
    cx: &'a mut App,
}

impl Painter<'_> {
    fn icon(&mut self, name: &'static str, pos: Point<Pixels>, dim: f32, color: u32) {
        let rect = Bounds::new(pos, size(px(dim), px(dim)));
        let _ = self.w.paint_svg(
            rect,
            name.into(),
            None,
            Default::default(),
            rgb(color).into(),
            self.cx,
        );
    }

    fn text(
        &mut self,
        text: impl Into<SharedString>,
        size: f32,
        color: u32,
        rect: Bounds<Pixels>,
        align: TextAlign,
    ) {
        if rect.size.width < px(10.) {
            return;
        }
        let text = text.into();
        let font = self.w.text_style().font();
        let run = [TextRun {
            len: text.len(),
            font: font.clone(),
            color: rgb(color).into(),
            ..Default::default()
        }];
        let mut line = self
            .w
            .text_system()
            .shape_line(text.clone(), px(size), &run, None);
        if line.width() > rect.size.width {
            let (short, runs) = self
                .cx
                .text_system()
                .line_wrapper(font, px(size))
                .truncate_line(text, rect.size.width, "…", &run, TruncateFrom::Middle);
            line = self
                .w
                .text_system()
                .shape_line(short, px(size), &runs, None);
        }
        self.w
            .with_content_mask(Some(ContentMask { bounds: rect }), |w| {
                let _ = line.paint(
                    rect.origin,
                    rect.size.height,
                    align,
                    Some(rect.size.width),
                    w,
                    self.cx,
                );
            });
    }

    fn file_preview(&mut self, tile: &Tile, item: &Item, rect: Bounds<Pixels>) {
        let (key, _, color) = kind_style(item.kind);
        let preview = rect.inset(px(2.));
        self.w.paint_quad(quad(
            rect,
            px(6.),
            rgb(0x131419),
            px(2.),
            rgb(if tile.selected { 0x83a9ff } else { 0x292b32 }),
            BorderStyle::Solid,
        ));
        let loaded = item.thumbnail.as_ref().is_some_and(|p| {
            cache::paint(
                &tile.cache,
                (p, item.miniature.as_ref()),
                preview,
                true,
                self.w,
                self.cx,
            )
        });
        if !loaded {
            let icon_size = (f32::from(rect.size.height) * 0.36).min(48.);
            let suffix = ext(item);
            let show_ext = icon_size > 31. && !suffix.is_empty();
            self.icon(
                key,
                rect.center()
                    - point(
                        px(icon_size / 2.),
                        px(icon_size / 2. + if show_ext { 10. } else { 0. }),
                    ),
                icon_size,
                color,
            );
            if show_ext {
                self.text(
                    suffix.to_uppercase(),
                    10.5,
                    color,
                    Bounds::new(
                        point(preview.origin.x, rect.center().y + px(icon_size / 2. - 4.)),
                        size(preview.size.width, px(16.)),
                    ),
                    TextAlign::Center,
                );
            }
        }
    }

    fn draw(&mut self, tile: &Tile, bounds: Bounds<Pixels>) {
        if !self.w.content_mask().bounds.intersects(&bounds) {
            return;
        }
        let item = &tile.index.items[tile.idx];
        let rect = Bounds::new(bounds.origin, size(bounds.size.width, tile.preview_height));
        if item.kind == Kind::Folder {
            folder::paint(
                &tile.cache,
                tile.index.folder_previews(item.id),
                rect,
                tile.selected,
                self.w,
                self.cx,
            );
        } else {
            self.file_preview(tile, item, rect);
        }
        if item.favorite {
            let pos = point(rect.right() - px(28.), rect.top() + px(6.));
            self.w.paint_quad(
                fill(Bounds::new(pos, size(px(22.), px(22.))), rgba(0x15161cdb))
                    .corner_radii(px(11.)),
            );
            self.icon("loved", pos + point(px(4.5), px(4.5)), 13., RED);
        }
        if item.rating != 0 {
            let pos = point(rect.left() + px(6.), rect.bottom() - px(23.));
            self.w.paint_quad(
                fill(
                    Bounds::new(pos, size(px(7. + 12. * item.rating as f32), px(17.))),
                    rgba(0x111215da),
                )
                .corner_radii(px(4.)),
            );
            for n in 0..item.rating {
                self.icon(
                    "rated",
                    pos + point(px(4. + 12. * n as f32), px(3.)),
                    11.,
                    GOLD,
                );
            }
        }
        let width = rect.size.width - px(6.);
        let x = rect.left() + px(3.);
        let line = |y, h| Bounds::new(point(x, rect.bottom() + px(y)), size(width, px(h)));
        let filename = name(item);
        let title = if filename.contains(['\r', '\n']) {
            filename.replace(['\r', '\n'], " ")
        } else {
            filename.into_owned()
        };
        self.text(
            title,
            12.5,
            if tile.selected { 0xffffff } else { TEXT },
            line(4., 20.),
            TextAlign::Left,
        );
        if !tile.info {
            return;
        }
        let caption = if tile.index.container(item) {
            let n = tile.index.children(item.catalog_id, &item.path).len();
            let contents = format!("{n} item{}", if n == 1 { "" } else { "s" });
            if width >= px(153.) && (!tile.multi_catalog || item.archived) {
                format!("{contents} · {}", byte_size(item.size))
            } else {
                contents
            }
        } else {
            byte_size(item.size)
        };
        let mut info = line(24., 17.);
        let source = tile
            .multi_catalog
            .then(|| tile.index.source(item.catalog_id))
            .flatten();
        let right = if item.archived {
            px(16.)
        } else if source.is_some() && width >= px(118.) {
            (width - px(65.)).min(px(114.))
        } else if width < px(123.)
            || tile.index.container(item) && width >= px(153.) && width < px(200.)
        {
            px(0.)
        } else {
            px(61.)
        };
        info.size.width -= right;
        self.text(
            caption,
            11.,
            if tile.selected { 0xadc3ee } else { FAINT },
            info,
            TextAlign::Left,
        );
        if item.archived {
            self.icon(
                "archive",
                point(info.right() + px(3.), info.top() + px(2.)),
                13.,
                GOLD,
            );
        } else if right > px(0.) {
            info.origin.x = info.right();
            info.size.width = right;
            if let Some(catalog) = source {
                self.text(catalog.name.clone(), 11., FAINT, info, TextAlign::Right);
            } else {
                self.text(item.kind.label(), 11., FAINT, info, TextAlign::Right);
            }
        }
    }
}

struct Tile {
    idx: usize,
    index: Arc<Index>,
    cache: Entity<cache::Previews>,
    selected: bool,
    info: bool,
    multi_catalog: bool,
    preview_height: Pixels,
}

impl Workspace {
    pub(super) fn tile(&self, pos: usize, width: f32, height: f32, cx: &Cx) -> Stateful<Div> {
        let selected = self.is_selected(pos);
        let tile = Tile {
            idx: self.results[pos],
            index: self.index.clone(),
            cache: self.cache.clone(),
            selected,
            info: self.grid_info,
            multi_catalog: self.list.multi_catalog,
            preview_height: px(height),
        };
        div()
            .id(("tile", pos))
            .w(px(width))
            .h(px(height + if self.grid_info { 52. } else { 35. }))
            .flex_none()
            .rounded(px(8.))
            .p(px(4.))
            .cursor_pointer()
            .when(selected, |e| e.bg(rgb(0x273652)))
            .hover(move |e| e.bg(rgb(if selected { ACTIVE } else { BAR })))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, cx| Painter { w, cx }.draw(&tile, bounds),
                )
                .size_full(),
            )
            .map(|e| self.item_events(e, pos, cx))
    }
}
