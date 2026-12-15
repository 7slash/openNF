//! A folder fills the thumbnail itself. Paint the front last so the prints
//! disappear behind its curved lip, including at small grid sizes.
use super::*;

pub(super) fn preview(
    cache: &Entity<cache::Previews>,
    index: &Arc<Index>,
    id: i64,
    selected: bool,
) -> impl IntoElement {
    let cache = cache.clone();
    let index = index.clone();
    canvas(
        |_, _, _| (),
        move |bounds, _, w, cx| {
            paint(&cache, index.folder_previews(id), bounds, selected, w, cx);
        },
    )
    .size_full()
}

pub(super) fn paint<'a>(
    cache: &Entity<cache::Previews>,
    previews: impl Iterator<Item = &'a Path>,
    bounds: Bounds<Pixels>,
    selected: bool,
    w: &mut Window,
    cx: &mut App,
) {
    if !bounds.intersects(&w.content_mask().bounds) || bounds.is_empty() {
        return;
    }
    let width = bounds.size.width.min(bounds.size.height * 1.46);
    let height = bounds.size.height.min(width * 0.74);
    let rect = Bounds::centered_at(bounds.center(), size(width, height)).inset(px(1.5));
    if rect.is_empty() {
        return;
    }
    let rim = if selected { px(2.5) } else { px(1.) };
    let edge = rgb(if selected { 0xc0dcff } else { 0x78a9ed });
    let at = |x, y| rect.origin + point(rect.size.width * x, rect.size.height * y);
    let layer = |w: &mut Window, front: bool, top, bottom| {
        let outline = |mut p: PathBuilder| {
            if front {
                p.move_to(at(0., 0.62));
                p.curve_to(at(0.045, 0.56), at(0., 0.56));
                p.line_to(at(0.405, 0.56));
                p.cubic_bezier_to(at(0.50, 0.625), at(0.45, 0.56), at(0.43, 0.625));
                p.cubic_bezier_to(at(0.595, 0.56), at(0.57, 0.625), at(0.55, 0.56));
                p.line_to(at(0.955, 0.56));
                p.curve_to(at(1., 0.62), at(1., 0.56));
            } else {
                p.move_to(at(0., 0.14));
                p.curve_to(at(0.045, 0.08), at(0., 0.08));
                p.cubic_bezier_to(at(0.115, 0.), at(0.08, 0.08), at(0.065, 0.));
                p.line_to(at(0.29, 0.));
                p.cubic_bezier_to(at(0.38, 0.08), at(0.335, 0.), at(0.33, 0.08));
                p.line_to(at(0.955, 0.08));
                p.curve_to(at(1., 0.14), at(1., 0.08));
            }
            p.line_to(at(1., 0.94));
            p.curve_to(at(0.955, 1.), at(1., 1.));
            p.line_to(at(0.045, 1.));
            p.curve_to(at(0., 0.94), at(0., 1.));
            p.close();
            p.build()
        };
        if let Ok(path) = outline(PathBuilder::fill()) {
            w.paint_path(
                path,
                linear_gradient(
                    180.,
                    linear_color_stop(rgb(top), 0.),
                    linear_color_stop(rgb(bottom), 1.),
                ),
            );
        }
        if let Ok(path) = outline(PathBuilder::stroke(rim)) {
            w.paint_path(path, edge);
        }
    };
    layer(w, false, 0x407ad1, 0x213452);
    let paper = (width * 0.012).clamp(px(1.), px(4.));
    let mut previews = previews.peekable();
    let mut i = 0;
    while let Some(path) = previews.next() {
        let single = i == 0 && previews.peek().is_none();
        let frame = Bounds::new(
            at(0.045 + i as f32 * 0.31, 0.18),
            size(
                rect.size.width * if single { 0.38 } else { 0.29 },
                rect.size.height * 0.48,
            ),
        );
        let photo = frame.inset(paper);
        i += 1;
        if photo.is_empty() || !w.content_mask().bounds.intersects(&photo) {
            continue;
        }
        if let Some(image) = cache.update(cx, |cache, cx| cache.get(path, photo, w, cx)) {
            w.paint_quad(fill(frame, rgb(0xf3f1eb)));
            let fit = ObjectFit::Cover.get_bounds(photo, image.size(0));
            let _ = w.paint_image(photo, fit, Default::default(), image, 0, false);
        }
    }
    layer(w, true, 0x30435f, 0x1c293d);
}
