use gpui::{prelude::*, *};
use opennf::media::Kind;
use std::borrow::Cow;

pub const BASE: u32 = 0x17181c;
pub const PANEL: u32 = 0x202126;
pub const BAR: u32 = 0x26272d;
pub const LINE: u32 = 0x34353b;
pub const FAINT: u32 = 0x999eac;
pub const SOFT: u32 = 0xb5b7c2;
pub const TEXT: u32 = 0xe7e8ef;
pub const ACCENT: u32 = 0x91b1ff;
pub const BLUE: u32 = 0x416ddd;
pub const ACTIVE: u32 = 0x2b3957;
pub const GOOD: u32 = 0x62ce9c;
pub const GOLD: u32 = 0xf4bd69;
pub const RED: u32 = 0xff9292;
pub const DEFAULT_SIDEBAR_WIDTH: f32 = 212.;
pub const RIGHT: f32 = 274.;

pub struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let bytes = match path {
            "library.svg" => Cow::Borrowed(&include_bytes!("../assets/library.svg")[..]),
            "icon.svg" => Cow::Borrowed(&include_bytes!("../assets/icon.svg")[..]),
            _ => {
                // All glyphs share the same grid, line weight and corner treatment.
                let d = match path {
                    "settings" => {
                        "M9 4l1-2h4l1 2 2 1 2.4-.2 2 3.4L20 10v4l1.4 1.8-2 3.4L17 19l-2 1-1 2h-4l-1-2-2-1-2.4.2-2-3.4L4 14v-4L2.6 8.2l2-3.4L7 5zM15.5 12a3.5 3.5 0 1 1-7 0 3.5 3.5 0 0 1 7 0"
                    }
                    "collection" => "M3 8h18v11q0 2-2 2H5q-2 0-2-2zM5 5h14M8 2h8M9 12h6",
                    "actions" => {
                        "M8 8V5a3 3 0 1 0-3 3h14a3 3 0 1 0-3-3v14a3 3 0 1 0 3-3H5a3 3 0 1 0 3 3z"
                    }
                    "library" => "M3 4h4v16H3zM10 4h3v16h-3zM16 5l3-1 3 15-3 1z",
                    "clock" => "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0M12 6v6l4 2",
                    "heart" | "loved" => "M12 20 4 12C-2 5 7 0 12 7 17 0 26 5 20 12Z",
                    "drive" => {
                        "M3 13 6 5h12l3 8M4 13h16q1.5 0 1.5 2v3q0 2-2 2h-15q-2 0-2-2v-3q0-2 1.5-2M17.5 16.5H18M6 16.5h4"
                    }
                    "copy" => "M9 8h10q2 0 2 2v9q0 2-2 2h-9q-2 0-2-2v-9q0-2 1-2M4 15H3V3h12v1",
                    "grid" => "M3 3h7v7H3zM14 3h7v7h-7zM14 14h7v7h-7zM3 14h7v7H3z",
                    "list" => "M3 5h1m4 0h13M3 12h1m4 0h13M3 19h1m4 0h13",
                    "details" => "M3 4h6v6H3zM13 5h8m-8 4h5M3 14h6v6H3zM13 15h8m-8 4h5",
                    "columns" => "M2 5q0-1 1-1h18q1 0 1 1v14q0 1-1 1H3q-1 0-1-1zM9 4v16m6-16v16",
                    "gallery" => "M3 4h18v12H3zM3 20h4m3 0h4m3 0h4",
                    "fullscreen" => "M4 9V4h5m6 0h5v5m0 6v5h-5m-6 0H4v-5",
                    "inspector" => "M3 5q0-1 1-1h16q1 0 1 1v14q0 1-1 1H4q-1 0-1-1zM14 4v16",
                    "sidebar" => "M3 5q0-1 1-1h16q1 0 1 1v14q0 1-1 1H4q-1 0-1-1zM9 4v16",
                    "image" => {
                        "M3 5q0-2 2-2h14q2 0 2 2v14q0 2-2 2H5q-2 0-2-2zM3 17l5-5 4 4 5-6 4 5M11 8a1.7 1.7 0 1 1-3.4 0 1.7 1.7 0 1 1 3.4 0"
                    }
                    "video" => "M4 5h10q1 0 1 1v12q0 1-1 1H4q-2 0-2-2V7q0-2 2-2M15 10l7-4v12l-7-4",
                    "audio" => {
                        "M9 17V6l11-3v12M9 17a3.3 2.8 0 1 1-6.6 0 3.3 2.8 0 1 1 6.6 0M20 15a3.3 2.8 0 1 1-6.6 0 3.3 2.8 0 1 1 6.6 0M9 10l11-3"
                    }
                    "document" => "M5 2h9l5 5v15H5zM14 2v6h5M8 12h8m-8 4h6",
                    "archive" => "M3 4h18v5H3zm2 5v11h14V9m-9 4h4",
                    "folder" => "M2 6q0-2 2-2h5l3 3h8q2 0 2 2v9q0 2-2 2H4q-2 0-2-2zM2 10h20",
                    "code" => "m7 7-5 5 5 5M17 7l5 5-5 5M14 4l-4 16",
                    "design" => "m3 9 9-6 9 6-9 6ZM3 13l9 6 9-6",
                    "other" => "M5 2h9l5 5v15H5zM14 2v6h5",
                    "search" => "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15 15l6 6",
                    "plus" => "M4 12h16M12 4v16",
                    "minus" => "M4 12h16",
                    "maximize" => "M5 5h14v14H5z",
                    "prev" => "m15 5-7 7 7 7",
                    "next" => "m9 5 7 7-7 7",
                    "down" => "m5 9 7 7 7-7",
                    "up" => "m5 15 7-7 7 7",
                    "back" => "M12 20V4m-6 6 6-6 6 6",
                    "close" => "M5 5l14 14M5 19 19 5",
                    "check" => "m4 12 5 5L20 6",
                    "sort" => "M4 6h12M4 11h8M4 16h4m10-6v10m-4-4 4 4 4-4",
                    "filter" => {
                        "M3 7h3m5 0h10M3 17h10m5 0h3M11 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0M18 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0"
                    }
                    "refresh" => {
                        "M20 10A8 8 0 0 0 6 6L3 9m0-6v6h6M4 14a8 8 0 0 0 14 4l3-3m0 6v-6h-6"
                    }
                    "open" => "M13 4h7v7M20 4l-10 10M9 5H4v15h15v-5",
                    "star" | "rated" => "m12 2 3 6.5 7 1-5 5 1.2 7-6.2-3.4-6.2 3.4 1.2-7-5-5 7-1Z",
                    "tag" => "M3 4h9l10 10-8 8L3 11zM8 8a.75.75 0 1 1-1.5 0 .75.75 0 1 1 1.5 0",
                    "help" => {
                        "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0M9 9c0-4 7-4 6 0 0 2-3 2-3 5m0 3h.1"
                    }
                    "export" => "M12 3v12m-5-5 5 5 5-5M4 15v5h16v-5",
                    "trash" => "M3 6h18M9 6V3h6v3M6 6l1 15h10l1-15m-8 4v7m4-7v7",
                    "bookmark" => "M6 3h12v18l-6-4-6 4Z",
                    "edit" => "M4 16 17 3l4 4L8 20l-5 1zM14 6l4 4",
                    "more" => "M4 12h1m6.5 0h1m6.5 0h1",
                    _ => return Ok(None),
                };
                let fill = if matches!(path, "loved" | "rated") {
                    "black"
                } else {
                    "none"
                };
                let width = if path == "more" { 3. } else { 1.7 };
                Cow::Owned(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="{d}" stroke="black" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round" fill="{fill}"/></svg>"#).into_bytes())
            }
        };
        Ok(Some(bytes))
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(vec![])
    }
}
pub fn kind_style(k: Kind) -> (&'static str, &'static str, u32) {
    match k {
        Kind::Folder => ("folder", "Folders", 0x83bafa),
        Kind::Image => ("image", "Images", 0x79caad),
        Kind::Video => ("video", "Videos", 0xb99bf5),
        Kind::Audio => ("audio", "Audio", 0xee93aa),
        Kind::Document => ("document", "Documents", 0x82adfb),
        Kind::Design => ("design", "Design", 0xd797f6),
        Kind::Archive => ("archive", "Archives", 0xe4b675),
        Kind::Code => ("code", "Code", 0x77c7dd),
        Kind::Other => ("other", "Other", 0xadb1bf),
    }
}
pub fn glyph(key: &'static str, size: f32, color: u32) -> Svg {
    svg()
        .path(key)
        .size(px(size))
        .flex_none()
        .text_color(rgb(color))
}
pub fn row() -> Div {
    div().flex().items_center()
}
pub fn col() -> Div {
    div().flex().flex_col()
}
pub fn label(text: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .text_color(rgb(color))
        .truncate()
        .child(text.into())
}
pub fn bold(text: impl Into<SharedString>, size: f32, color: u32) -> Div {
    label(text, size, color).font_weight(FontWeight::SEMIBOLD)
}
pub fn line() -> Div {
    div().h(px(1.)).flex_none().w_full().bg(rgb(LINE))
}
pub fn rule() -> Div {
    div()
        .w(px(1.))
        .flex_none()
        .h(px(17.))
        .mx(px(5.))
        .bg(rgb(LINE))
}
pub fn dot(color: u32) -> Div {
    div().flex_none().size(px(7.)).rounded_full().bg(rgb(color))
}
pub struct Tip(pub String);
impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .text_color(rgb(TEXT))
            .text_size(px(12.))
            .line_height(px(16.))
            .child(self.0.clone())
            .max_w(px(475.))
            .px(px(9.))
            .py(px(4.))
            .bg(rgb(0x101115))
            .border_1()
            .border_color(rgb(LINE))
            .rounded(px(5.))
            .shadow_md()
    }
}
pub fn icon_btn(
    id: impl Into<ElementId>,
    key: &'static str,
    tip: impl Into<String>,
    active: bool,
) -> Stateful<Div> {
    let tip = tip.into();
    row()
        .id(id)
        .role(Role::Button)
        .aria_label(tip.clone())
        .justify_center()
        .size(px(29.))
        .flex_none()
        .rounded(px(5.))
        .cursor_pointer()
        .when(active, |e| e.bg(rgb(0x3a4357)))
        .hover(|s| s.bg(rgb(0x3b3e48)))
        .child(glyph(key, 16., if active { ACCENT } else { SOFT }))
        .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
}
pub fn button(
    id: &'static str,
    title: &'static str,
    icon: &'static str,
    primary: bool,
) -> Stateful<Div> {
    row()
        .id(id)
        .role(Role::Button)
        .aria_label(title)
        .h(px(31.))
        .flex_none()
        .px(px(11.))
        .gap(px(7.))
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .bg(rgb(if primary { BLUE } else { 0x30323a }))
        .border_1()
        .border_color(rgb(if primary { 0x5e86eb } else { 0x40424b }))
        .hover(|s| s.opacity(0.87))
        .when(!icon.is_empty(), |e| e.child(glyph(icon, 15., TEXT)))
        .child(
            label(title, 12.5, if primary { 0xffffff } else { TEXT })
                .font_weight(FontWeight::MEDIUM),
        )
}
