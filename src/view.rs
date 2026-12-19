//! 画面の組み立て（ヘッダー・ファイル一覧・プレビュー・リネーム案）

use std::sync::{Arc, LazyLock, OnceLock};
use std::time::Duration;

use crate::theme::{KEY_LINE, alpha, bad, current, hairline, ink, muted, page_edge, proposal_mark, score_colors, shade, tag, veil, warn};
use gpui::{
    BorderStyle, Bounds, PathBuilder, UnderlineStyle, canvas, fill, outline, size,
    Animation, AnimationExt, BoxShadow, Context, CursorStyle, ExternalPaths, MouseButton, MouseDownEvent, MouseMoveEvent, ScrollEvent, relative, HighlightStyle, Image, ImageFormat, SharedString, StyledText,
    Window, WindowControlArea, div, hsla, img, linear_color_stop, linear_gradient, point, prelude::*, px, rgb, rgba,
};

use crate::naming;
use crate::{Item, Preview, Renamer, State, file_name};

/// 画面左上のアイコン
static LOGO: LazyLock<Arc<Image>> =
    LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Png, include_bytes!("../assets/icon.png").to_vec())));

/// 何も読み込んでいないときに、薄く出す絵
static MASCOT: LazyLock<Arc<Image>> =
    LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Webp, include_bytes!("../assets/mascot.webp").to_vec())));

/// 線画アイコンのフォント。Windows 11 と 10 で名前が違う
static ICON_FONT: OnceLock<&str> = OnceLock::new();

pub(crate) fn icon_font() -> &'static str {
    ICON_FONT.get().copied().unwrap_or("Segoe Fluent Icons")
}

/// 上から下（angle=180）や斜めの2色
pub(crate) fn grad(angle: f32, from: u32, to: u32) -> gpui::Background {
    linear_gradient(angle, linear_color_stop(rgba(from), 0.), linear_color_stop(rgba(to), 1.))
}

/// 面の明るさは3段：地（ウィンドウ）→ ペイン → 浮いた面（カード・下段）
fn panel_color() -> u32 {
    alpha(current().panel, 0xf2)
}

fn raised_color() -> u32 {
    alpha(current().raised, 0xff)
}

fn glass() -> gpui::Div {
    div().rounded(px(14.)).border_1().border_color(rgba(veil(0x24))).bg(rgba(panel_color())).overflow_hidden()
}

/// ペインの下段。少し明るい地と線で区切る（色は付けない）
fn footer() -> gpui::Div {
    div().flex_none().border_t_1().border_color(rgba(veil(0x24))).bg(rgba(raised_color()))
}

/// 1割ほど濃くする
fn darken(color: u32) -> u32 {
    [16, 8, 0].iter().fold(0, |out, s| out | ((((color >> s) & 0xff) * 88 / 100) << s))
}

/// プレビューの画像と、抽出した言葉の場所の色。全体が枠に収まる大きさで中央に描く。
/// img() は幅いっぱいに広がって下が切れることがあり、色の位置も合わなくなるので、両方を同じ計算で描く
fn page_view(image: Arc<Image>, boxes: Vec<([f32; 4], usize)>, is_page: bool) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            // 読み込みが終わると描き直される
            let Some(data) = image.clone().use_render_image(window, cx) else { return };
            let natural = data.size(0);
            let aspect = natural.width.0 as f32 / natural.height.0.max(1) as f32;
            let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let (w, h) = if bw / bh > aspect { (bh * aspect, bh) } else { (bw, bw / aspect) };
            let (left, top) = ((bw - w) / 2., (bh - h) / 2.);
            let page = Bounds::new(bounds.origin + point(px(left), px(top)), size(px(w), px(h)));
            // 明るい地では、白いページが浮くように薄い影を敷く
            if is_page && current().is_light {
                window.paint_drop_shadows(page, Default::default(), &soft_shadow());
            }
            let _ = window.paint_image(page, page, Default::default(), data, 0, false);
            // ページの端が分かるように、薄い枠を付ける
            if is_page {
                window.paint_quad(outline(page, rgba(page_edge()), BorderStyle::Solid));
            }
            for ([x, y, rw, rh], n) in &boxes {
                let origin = page.origin + point(px(x * w), px(y * h));
                // 字が読めるように、濃い色を薄く重ねる
                window.paint_quad(fill(Bounds::new(origin, size(px(rw * w), px(rh * h))), rgba(alpha(MARKER[(*n).min(3)], 0x4d))));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
/// 画像に重ねる色（KEY_COLORS と同じ並びの、濃い方）
const MARKER: [u32; 4] = [0x3b82f6, 0x22c55e, 0xeab308, 0xec4899];

/// 拡張子ごとの、アイコンの色と中の印
fn icon_of(name: &str) -> (Mark, u32) {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "pdf" => (Mark::Text("PDF"), 0xe5383b),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" => (Mark::Picture, 0x0e93d8),
        "doc" | "docx" => (Mark::Text("W"), 0x2b6cd4),
        "xls" | "xlsx" | "csv" => (Mark::Text("X"), 0x1f9d57),
        "ppt" | "pptx" => (Mark::Text("P"), 0xe0621b),
        "zip" | "tar" | "gz" | "tgz" | "bz" | "bz2" | "tbz" | "tbz2" | "lzh" | "lha" | "lhz" => (Mark::Text("ZIP"), 0xc98a00),
        "html" | "htm" => (Mark::Text("</>"), 0xf5791f),
        "md" | "markdown" => (Mark::Text("M↓"), 0x9b45cc),
        "xml" | "json" | "jsonl" | "yaml" | "yml" | "toml" | "ini" => (Mark::Text("{ }"), 0xd6457e),
        "rs" | "py" | "js" | "jsx" | "ts" | "tsx" | "css" | "c" | "h" | "cpp" | "cs" | "java" | "go" | "ps1" | "bat" | "sh" | "sql" => (Mark::Text("</>"), 0x12a3a0),
        "txt" | "log" => (Mark::Text("TXT"), 0x6b7788),
        _ => (Mark::Lines, 0x6b7788),
    }
}

enum Mark {
    Text(&'static str),
    Picture,
    Lines,
}

/// 角を折った書類の形に色を塗り、白い印を載せる
fn file_icon(name: &str) -> gpui::Div {
    let (mark, color) = icon_of(name);
    let label = div().absolute().left_0().right_0().bottom(px(5.)).flex().justify_center().text_color(rgb(0xffffff));
    let label = match mark {
        Mark::Text(text) => label
            .font_weight(gpui::FontWeight::BOLD)
            .text_size(px(if text.len() > 2 && text != "M↓" { 10. } else { 14. }))
            .child(text),
        Mark::Picture => label.font_family(icon_font()).text_size(px(17.)).child("\u{eb9f}"),
        Mark::Lines => label.font_family(icon_font()).text_size(px(17.)).child("\u{e8a5}"),
    };
    div().relative().w(px(30.)).h(px(36.)).flex_none().child(sheet_shape(color)).child(label)
}

fn sheet_shape(color: u32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let (r, fold) = (4., 9.);
            let mut page = PathBuilder::fill();
            page.move_to(at(r, 0.));
            page.line_to(at(w - fold, 0.));
            page.line_to(at(w, fold));
            page.line_to(at(w, h - r));
            page.curve_to(at(w - r, h), at(w, h));
            page.line_to(at(r, h));
            page.curve_to(at(0., h - r), at(0., h));
            page.line_to(at(0., r));
            page.curve_to(at(r, 0.), at(0., 0.));
            page.close();
            if let Ok(path) = page.build() {
                window.paint_path(path, rgb(color));
            }
            // 折り返した角は、白を重ねて明るくする
            let mut corner = PathBuilder::fill();
            corner.move_to(at(w - fold, 0.));
            corner.line_to(at(w, fold));
            corner.line_to(at(w - fold, fold));
            corner.close();
            if let Ok(path) = corner.build() {
                window.paint_path(path, rgba(0xffffff80));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
fn size_label(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{} B", bytes),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.),
    }
}

fn pill(text: &'static str, fg: u32, bg: u32) -> gpui::Div {
    div().flex_none().px_2().py_0p5().rounded_full().border_1().border_color(rgba(alpha(shade(fg), 0x40))).text_size(px(11.)).text_color(rgb(shade(fg))).bg(rgba(bg)).child(text)
}

pub(crate) fn soft_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        // 明るい地では、濃い影が半透明の面に透けてにじむので、ごく薄くする
        color: hsla(0., 0., 0., if current().is_light { 0.07 } else { 0.28 }),
        offset: point(px(0.), px(2.)),
        blur_radius: px(10.),
        spread_radius: px(0.),
        inset: false,
    }]
}

pub(crate) fn button(id: &'static str, label: &'static str, primary: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(34.))
        .px_4()
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .rounded(px(10.))
        .border_1()
        .border_color(rgba(if primary { veil(0x3d) } else { veil(0x1f) }))
        .bg(if primary { grad(135., alpha(current().accent, 0xff), alpha(current().accent, 0xff)) } else if current().is_light { grad(180., alpha(current().raised, 0xff), alpha(current().raised, 0xff)) } else { grad(180., veil(0x1c), veil(0x0d)) })
        .text_color(rgb(if primary { 0xffffff } else { ink() }))
        .shadow(soft_shadow())
        .cursor_pointer()
        .hover(move |s| {
            let s = s.border_color(rgba(veil(0x66)));
            // 明るいテーマの主ボタンは、乗せると少し濃くして押せる感触を出す
            if primary && current().is_light { s.bg(rgb(darken(current().accent))) } else { s }
        })
        .active(|s| s.opacity(0.75))
        .child(label)
}

impl Renamer {
    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 掴んで動かせる場所。ボタンを中に入れると押せなくなるので、並べて置く
        let drag = || div().h_full().flex().items_center().window_control_area(WindowControlArea::Drag);
        let control = |id: &'static str, glyph: &'static str, area: WindowControlArea, hover: u32| {
            div()
                .id(id)
                .w(px(46.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .font_family(icon_font())
                .text_size(px(10.))
                .hover(move |s| s.bg(rgba(hover)))
                .window_control_area(area)
                .child(glyph)
        };
        let cloud = self.settings.reader().is_cloud();
        let max_glyph = if window.is_maximized() { "\u{e923}" } else { "\u{e922}" };
        div()
            .h(px(48.))
            .flex_none()
            .flex()
            .items_center()
            .child(
                drag()
                    .pl_4()
                    .gap_2()
                    .child(img(LOGO.clone()).size(px(26.)))
                    .child(div().text_size(px(16.)).font_weight(gpui::FontWeight::BOLD).child("Mimir-wand"))
                    .child(div().text_size(px(11.)).text_color(rgb(crate::theme::muted())).child(concat!("v", env!("CARGO_PKG_VERSION")))),
            )
            .child(drag().flex_1())
            // 読み取り先は、歯車のすぐ左に置く
            .child(
                div()
                    .id("model")
                    .mr_2()
                    .px_4()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(veil(0x1f)))
                    .bg(grad(180., veil(0x14), veil(0x08)))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgba(veil(0x4d))))
                    .child(div().size(px(8.)).rounded_full().bg(rgb(if cloud { 0xf59e0b } else { 0x22a34a })))
                    .child(format!("{}（{}）", self.settings.reader().label(), self.settings.reader().place()))
                    .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
            )
            .child(
                div()
                    .id("gear")
                    .size(px(32.))
                    .mr_2()
                    .rounded_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(icon_font())
                    .text_size(px(15.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgba(veil(0x1a))))
                    .child("\u{e713}")
                    .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
            )
            .child(control("min", "\u{e921}", WindowControlArea::Min, veil(0x1a)))
            .child(control("max", max_glyph, WindowControlArea::Max, veil(0x1a)))
            .child(control("close", "\u{e8bb}", WindowControlArea::Close, 0xe81123ff))
    }

    fn row(&self, ix: usize, item: &Item, cx: &mut Context<Self>) -> impl IntoElement {
        let name = file_name(&item.path);
        let sub: SharedString = match (&item.state, item.candidates.get(item.chosen)) {
            (State::Ready, Some(c)) => format!("→ {}", c.stem).into(),
            (State::Analyzing, _) => "解析中".into(),
            (State::Renamed, _) => format!("改名済み・{}", size_label(item.size)).into(),
            _ => size_label(item.size).into(),
        };
        let status: gpui::AnyElement = match &item.state {
            State::Waiting => div().text_size(px(12.)).text_color(rgb(muted())).child("待機").into_any_element(),
            // 解析中はゆっくり点滅する点
            State::Analyzing => div()
                .size(px(12.))
                .rounded_full()
                .bg(rgb(current().accent))
                .with_animation(("busy", ix), Animation::new(Duration::from_millis(1100)).repeat(), |d, t| {
                    d.opacity(0.25 + 0.75 * (1. - (2. * t - 1.).abs()))
                })
                .into_any_element(),
            State::Ready => {
                let (bg, border, fg) = tag();
                pill("確認待ち", 0xc3cad5, bg).border_color(rgba(border)).text_color(rgb(fg)).into_any_element()
            }
            State::Renamed => pill("完了", 0x86c8a0, veil(0x0a)).into_any_element(),
            State::Skipped => div().text_size(px(12.)).text_color(rgb(muted())).child("スキップ").into_any_element(),
            State::Failed(_) => pill("失敗", 0xf87171, 0xef444433).into_any_element(),
        };
        div()
            .id(("item", ix))
            .px_2()
            .py_2()
            .rounded(px(10.))
            .border_1()
            .border_color(rgba(if ix == self.current { alpha(current().accent, 0x80) } else { 0x00000000 }))
            .cursor_pointer()
            .when(ix == self.current, |d| d.bg(rgba(alpha(current().accent, 0x14))))
            .when(ix != self.current, |d| d.hover(|s| s.bg(rgba(veil(0x0f)))))
            .flex()
            .items_center()
            .gap_3()
            .child(file_icon(&name))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().child(name))
                    .child(div().truncate().text_size(px(12.)).text_color(rgb(muted())).child(sub)),
            )
            .child(status)
            .on_click(cx.listener(move |this, _, _, cx| this.select(ix, cx)))
    }

    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<_> = self.items.iter().enumerate().map(|(ix, item)| self.row(ix, item, cx).into_any_element()).collect();
        let count = self.items.len();
        glass()
            .w(px(320.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(44.))
                    .flex_none()
                    .pl_4()
                    .pr_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(12.)).text_color(rgb(muted())).child({
                        let left = self.items.iter().filter(|i| matches!(i.state, State::Waiting | State::Analyzing)).count();
                        if left > 0 { format!("ファイル　{count} 件（読み取り中　残り {left} 件）") } else { format!("ファイル　{count} 件") }
                    }))
                    .when(count > 0, |d| {
                        d.child(
                            button("clear-list", "クリア", false)
                                .h(px(28.))
                                .px_3()
                                .text_size(px(12.))
                                .on_click(cx.listener(|this, _, window, cx| this.clear_list(window, cx))),
                        )
                    }),
            )
            .child(div().id("list").flex_1().min_h_0().overflow_y_scroll().px_2().flex().flex_col().gap_1().children(rows))
            .child(
                footer()
                    .px_4()
                    .py_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(13.)).text_color(rgb(ink())).child(format!("{} 件中 {} 件目", count, (self.current + 1).min(count))))
                    .child(button("all", "一括適用", false).on_click(cx.listener(|this, _, _, cx| this.apply_all(cx)))),
            )
    }

    fn center(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let item = self.items.get(self.current);
        let (page, pages) = self.preview.as_ref().map(|p| (p.page, p.pages)).unwrap_or((0, 1));
        let name = item.map(|i| file_name(&i.path)).unwrap_or_default();
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_uppercase()).unwrap_or_default();
        let info = match item {
            Some(i) if ext == "PDF" => format!("PDF・{} ページ・{}", pages, size_label(i.size)),
            Some(i) => format!("{}・{}", ext, size_label(i.size)),
            None => String::new(),
        };
        // 紙のように見せる白い面
        let paper = || div().bg(rgb(0xf5f3ee)).text_color(rgb(0x1f2329)).rounded_sm().shadow(soft_shadow());
        let zoom = self.zoom;
        let pan = self.pan;
        // PDF は、ページの画像と抜き出した本文を切り替えられる
        let as_text = self.show_source && matches!(&self.preview, Some(p) if !p.text.is_empty());
        let has_image = matches!(&self.preview, Some(Preview { image: Some(_), .. })) && !as_text;
        let keys = item
            .map(|i| {
                let f = &i.fields;
                crate::mark::Keys::new(&naming::normalize_date(&f.date), &f.kind, &f.subject, if f.picture { &f.name } else { &f.org })
            })
            .unwrap_or_default();
        let body = match &self.preview {
            Some(Preview { image: Some(image), .. }) if !as_text => div().size_full().child(
                div()
                    .id("zoom-area")
                    .size_full()
                    .relative()
                    .overflow_hidden()
                    .cursor(if zoom > 1. { CursorStyle::OpenHand } else { CursorStyle::Arrow })
                    .child(
                        div()
                            .absolute()
                            .w(relative(zoom))
                            .h(relative(zoom))
                            .left(relative((1. - zoom) / 2.))
                            .top(relative((1. - zoom) / 2.))
                            .child(
                                div()
                                    .size_full()
                                    .relative()
                                    .left(px(pan.0))
                                    .top(px(pan.1))
                                    .child({
                                        let page = self.preview.as_ref().filter(|p| p.pages > 0 && p.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")));
                                        let boxes = page.and_then(|p| p.layout.as_ref()).map(|l| l.boxes(&keys)).unwrap_or_default();
                                        page_view(image.clone(), boxes, page.is_some())
                                    }),
                            ),
                    )
                    // ホイールで拡大・縮小、ドラッグで移動、ダブルクリックで切り替え
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                        let delta = f32::from(event.delta.pixel_delta(window.line_height()).y);
                        if delta != 0. {
                            this.set_zoom(this.zoom * if delta > 0. { 1.2 } else { 1. / 1.2 }, cx);
                        }
                    }))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        if event.click_count == 2 {
                            this.set_zoom(if this.zoom > 1. { 1. } else { 2.5 }, cx);
                        } else {
                            this.drag = Some(event.position);
                        }
                    }))
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        let Some(from) = this.drag else { return };
                        if event.pressed_button != Some(MouseButton::Left) {
                            this.drag = None;
                            return;
                        }
                        this.drag = Some(event.position);
                        if this.zoom > 1. {
                            this.move_view(f32::from(event.position.x - from.x), f32::from(event.position.y - from.y), cx);
                        }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.drag = None)),
            ),
            Some(p) if !p.text.is_empty() => {
                let rich = p.rich.as_ref().filter(|_| !self.show_source);
                let code = rich.is_none() && !p.marks.is_empty();
                let sheet = paper()
                    .id(("text-preview", self.current * 2 + self.show_source as usize))
                    .w_full()
                    .max_w(px(if code { 900. } else { 640. }))
                    .h_full()
                    .overflow_y_scroll()
                    .p_6()
                    .text_size(px(13.));
                div().size_full().flex().justify_center().child(match rich {
                    Some(blocks) => sheet.child(crate::render::document(blocks, &keys)),
                    None if code => sheet.font_family("Consolas").text_size(px(12.5)).child(crate::render::code(p.text.clone(), &p.marks, &keys)),
                    None => sheet.child(crate::render::plain(p.text.clone(), &keys)),
                })
            }
            other => {
                let message = if other.is_some() {
                    "プレビューできません（「開く」で確認できます）"
                } else if item.is_some() {
                    "読み込み中…"
                } else {
                    "ここにファイルをドロップしてください"
                };
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(muted()))
                    // 文字の邪魔をしないように、薄くする。枠が低いときは絵の方を縮める
                    .when(item.is_none() && self.settings.show_mascot, |d| {
                        d.child(div().relative().w_full().max_w(px(440.)).h(px(440.)).min_h_0().opacity(if current().is_light { 0.55 } else { 0.4 }).child(page_view(MASCOT.clone(), Vec::new(), false)))
                    })
                    .child(message)
            }
        };
        let tool = |id: &'static str, glyph: &'static str| button(id, glyph, false).h(px(30.)).px(px(9.)).font_family(icon_font()).text_size(px(13.));
        let path = item.map(|i| i.path.clone());
        let chips: Vec<_> = item
            .map(|i| {
                let f = &i.fields;
                [(if f.date_from_exif { "撮影日" } else { "日付" }, naming::normalize_date(&f.date)), (if f.picture { "種類" } else { "種別" }, f.kind.clone()), (if f.picture { "内容" } else { "議題" }, f.subject.clone()), (if f.picture { "名称" } else { "組織" }, if f.picture { f.name.clone() } else { f.org.clone() })]
                    .into_iter()
                    .enumerate()
                    .filter(|(_, (_, v))| !v.is_empty())
                    .map(|(n, (label, v))| {
                        div()
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(veil(0x1f)))
                            .bg(rgba(raised_color()))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(13.))
                            .child(div().size(px(9.)).rounded_full().bg(rgb(KEY_LINE[n])))
                            .child(format!("{}: {}", label, v))
                    })
                    .chain(f.place.as_ref().map(|p| {
                        div()
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .border_1()
                            .border_color(rgba(veil(0x26)))
                            .bg(rgba(veil(0x0d)))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(13.))
                            .child(format!("撮影地: {}", p.label))
                    }))
                    .collect()
            })
            .unwrap_or_default();
        glass()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(60.))
                    .flex_none()
                    .px_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .border_b_1()
                    .border_color(rgba(hairline()))
                    .when(item.is_some(), |d| d.child(file_icon(&name)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().font_weight(gpui::FontWeight::BOLD).child(name.clone()))
                            .child(div().text_size(px(12.)).text_color(rgb(muted())).child(info)),
                    )
                    .when(pages > 1 && !as_text, |d| {
                        d.child(tool("prev", "\u{e76b}").on_click(cx.listener(|this, _, _, cx| this.turn_page(-1, cx))))
                            .child(format!("{} / {}", page + 1, pages))
                            .child(tool("next", "\u{e76c}").on_click(cx.listener(|this, _, _, cx| this.turn_page(1, cx))))
                    })
                    .when(has_image, |d| {
                        d.child(tool("zoom-out", "\u{e71f}").on_click(cx.listener(|this, _, _, cx| this.set_zoom(this.zoom / 1.5, cx))))
                            .child(
                                div()
                                    .id("zoom-reset")
                                    .w(px(44.))
                                    .flex()
                                    .justify_center()
                                    .text_size(px(12.))
                                    .cursor_pointer()
                                    .child(format!("{}%", (zoom * 100.).round()))
                                    .on_click(cx.listener(|this, _, _, cx| this.set_zoom(1., cx))),
                            )
                            .child(tool("zoom-in", "\u{e8a3}").on_click(cx.listener(|this, _, _, cx| this.set_zoom(this.zoom * 1.5, cx))))
                    })
                    .when(self.preview.as_ref().is_some_and(|p| p.rich.is_some() || (p.image.is_some() && !p.text.is_empty())), |d| {
                        let text = match (self.preview.as_ref().is_some_and(|p| p.rich.is_some()), self.show_source) {
                            (true, true) => "整形",
                            // Word などは、元の書き方ではなく文字だけの版に切り替わる
                            (true, false) if self.preview.as_ref().is_some_and(|p| p.path.extension().is_some_and(|e| crate::office::is_office(&e.to_string_lossy().to_lowercase()))) => "本文",
                            (true, false) => "ソース",
                            (false, true) => "ページ",
                            (false, false) => "本文",
                        };
                        d.child(button("source", text, false).h(px(30.)).px(px(10.)).text_size(px(12.)).on_click(cx.listener(|this, _, _, cx| {
                            this.show_source = !this.show_source;
                            cx.notify();
                        })))
                    })
                    .when_some(path, |d, path| {
                        let folder = path.clone();
                        d.child(tool("open", "\u{e8a7}").on_click(move |_, _, cx| cx.open_with_system(&path)))
                            .child(tool("reveal", "\u{e838}").on_click(move |_, _, cx| cx.reveal_path(&folder)))
                    }),
            )
            .child(
                div().flex_1().min_h_0().p_5().bg(rgba(alpha(current().well, 0xff))).overflow_hidden().child(body.with_animation(
                    ("preview", self.current * 1000 + page as usize + if self.preview.is_some() { 500 } else { 0 }),
                    Animation::new(Duration::from_millis(220)).with_easing(gpui::ease_out_quint()),
                    |d, t| d.opacity(t),
                )),
            )
            .child(footer().min_h(px(62.)).p_3().flex().flex_wrap().items_center().gap_2().children(chips))
    }

    fn cards(&self, item: &Item, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let f = &item.fields;
        // 画像は4つ目の色を固有の名前に使う
        let fourth = if f.picture { f.name.clone() } else { f.org.clone() };
        let parts = [naming::normalize_date(&f.date), f.kind.clone(), f.subject.clone(), fourth];
        let ext = crate::archive::split_name(&item.path).1;
        item.candidates
            .iter()
            .enumerate()
            .map(|(n, c)| {
                let name = format!("{}{}", c.stem, ext);
                // 読み取った項目と同じ部分に、同じ色を付ける（重なる分は先のものだけ）
                let mut marks: Vec<(std::ops::Range<usize>, HighlightStyle)> = parts
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| n == 0 && !v.is_empty())
                    .filter_map(|(k, v)| {
                        let (bg, text, line) = proposal_mark(k);
                        let style = HighlightStyle {
                            color: Some(rgb(text).into()),
                            background_color: Some(rgba(bg).into()),
                            underline: Some(UnderlineStyle { thickness: px(if current().is_light { 1. } else { 1.5 }), color: Some(rgba(line).into()), wavy: false }),
                            ..Default::default()
                        };
                        name.find(v.as_str()).map(|at| (at..at + v.len(), style))
                    })
                    .collect();
                // 区切りと拡張子は、落ち着いた灰色にして読めるようにする
                if !marks.is_empty() {
                    let quiet = HighlightStyle { color: Some(rgb(muted()).into()), ..Default::default() };
                    let stem = name.len() - ext.len();
                    marks.extend(name[..stem].match_indices('_').map(|(at, _)| (at..at + 1, quiet)));
                    marks.push((stem..name.len(), quiet));
                }
                marks.sort_by_key(|(r, _)| r.start);
                let mut end = 0;
                marks.retain(|(r, _)| {
                    let keep = r.start >= end;
                    if keep {
                        end = r.end;
                    }
                    keep
                });
                let chosen = n == item.chosen;
                div()
                    .id(("cand", n))
                    .p_3()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgba(if chosen { alpha(current().accent, 0x80) } else { veil(0x17) }))
                    .bg(rgba(if chosen { alpha(current().accent, 0x14) } else { raised_color() }))
                    .when(!chosen, |d| d.hover(|s| s.border_color(rgba(veil(0x40)))))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size(px(24.))
                            .flex_none()
                            .rounded_md()
                            .bg(rgba(if chosen { veil(0x2e) } else { veil(0x14) }))
                            .text_color(rgb(if chosen { ink() } else { muted() }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.))
                            .child(format!("{}", n + 1)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(StyledText::new(name).with_highlights(marks))
                            .child(div().text_size(px(12.)).text_color(rgb(muted())).child(if n == 0 { format!("推奨・{}", c.note) } else { c.note.to_string() })),
                    )
                    .child(div().flex_none().text_size(px(13.)).text_color(rgb(if c.score < self.settings.min_score {
                        warn()
                    } else if n == 0 && c.score >= 90 {
                        score_colors().0
                    } else {
                        score_colors().1
                    })).child(format!("{}%", c.score)))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(n, cx)))
                    .into_any_element()
            })
            .collect()
    }

    fn side(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let item = self.items.get(self.current);
        let cards = item.map(|i| self.cards(i, cx)).unwrap_or_default();
        let note = match item.map(|i| &i.state) {
            Some(State::Failed(e)) => Some((e.clone(), bad())),
            // 読み込みの間は、下の枠で伝える
            Some(State::Analyzing | State::Waiting) if self.loading.is_some() => None,
            Some(State::Analyzing) => Some(("中身を読んでいます…".to_string(), muted())),
            Some(State::Waiting) => Some(("順番を待っています".to_string(), muted())),
            _ => None,
        };
        let ext = item.map(|i| crate::archive::split_name(&i.path).1).filter(|e| !e.is_empty());
        let can_reread = item.is_some_and(|i| matches!(i.state, State::Ready | State::Failed(_) | State::Skipped));
        glass()
            .w(px(390.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_4()
                    .pt_3()
                    .pb_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().font_weight(gpui::FontWeight::BOLD).child("リネーム案"))
                    .when(can_reread, |d| {
                        let glyph = if self.reread_open { "\u{e70e}" } else { "\u{e70d}" };
                        d.child(
                            button("reread", "読み直す", false)
                                .px_3()
                                .gap_2()
                                .text_size(px(12.))
                                .child(div().font_family(icon_font()).text_size(px(10.)).child(glyph))
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_reread(cx))),
                        )
                    }),
            )
            .when(can_reread && self.reread_open, |d| d.child(self.reread_menu(cx)))
            .when(item.is_some_and(|i| i.held.is_some()), |d| {
                d.child(
                    div()
                        .mx_4()
                        .mb_2()
                        .p_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(rgba(0xf59e0b66))
                        .bg(rgba(0xf59e0b14))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_size(px(12.))
                        .child(div().text_color(rgb(warn())).child("機密らしい内容があるので、まだ送っていません。中身を確かめてください"))
                        .child(div().flex().child(button("send-anyway", "それでもクラウドに送る", false).text_size(px(12.)).on_click(cx.listener(|this, _, _, cx| this.send_anyway(cx))))),
                )
            })
            .when_some(self.loading.filter(|_| item.is_some_and(|i| matches!(i.state, State::Analyzing | State::Waiting))), |d, (started, last)| d.child(loading_box(started, last)))
            .when_some(item.filter(|i| !i.read_by.is_empty()), |d, i| {
                d.child(div().px_4().pb_2().text_size(px(11.)).text_color(rgb(muted())).child(format!("読み取り: {}", i.read_by)))
            })
            .child(
                div()
                    .id("cards")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(cards)
                    .when_some(note, |d, (text, color)| d.child(div().text_color(rgb(color)).child(text))),
            )
            .child(
                footer()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().font_weight(gpui::FontWeight::BOLD).child("編集"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().min_w_0().flex().child(self.name_input.clone()))
                            .when_some(ext, |d, e| d.child(div().flex_none().px_2().py_1().rounded_md().bg(rgba(if current().is_light { tag().0 } else { veil(0x14) })).text_color(rgb(if current().is_light { tag().2 } else { muted() })).child(e))),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .child(button("skip", "スキップ (S)", false).on_click(cx.listener(|this, _, _, cx| this.skip(cx))))
                            .child(button("apply", "リネーム (Enter)", true).on_click(cx.listener(|this, _, window, cx| this.apply(window, cx)))),
                    )
                    .child(div().min_h(px(16.)).text_size(px(12.)).text_color(rgb(muted())).child(self.message.clone())),
            )
    }
}

impl Render for Renamer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        ICON_FONT.get_or_init(|| {
            let fluent = cx.text_system().all_font_names().iter().any(|f| f == "Segoe Fluent Icons");
            if fluent { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" }
        });
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add(paths.paths().to_vec(), cx)))
            .size_full()
            .flex()
            .flex_col()
            .font_family("Yu Gothic UI")
            .bg(rgba(self.settings.background()))
            .text_color(rgb(ink()))
            .text_size(px(14.))
            .child(self.header(window, cx))
            .child(div().flex_1().min_h_0().flex().gap(px(10.)).px(px(10.)).pb(px(10.)).child(self.list(cx)).child(self.center(cx)).child(self.side(cx)))
            .when(self.settings_open, |d| d.child(self.settings_panel(cx)))
            .when_some(self.wizard, |d, step| d.child(self.wizard_panel(step, cx)))
    }
}

/// モデルを読み込んでいる間の表示。進み具合は分からないので、かかった秒数と動くバーを出す
fn loading_box(started: std::time::Instant, last: Option<u32>) -> impl IntoElement {
    let note = last.map_or("初回は時間がかかることがあります".to_string(), |s| format!("前回は約{s}秒でした"));
    div()
        .mx_4()
        .mb_2()
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .rounded_lg()
        .border_1()
        .border_color(rgba(hairline()))
        .text_size(px(12.))
        .child(div().with_animation("loading", Animation::new(Duration::from_millis(1400)).repeat(), move |d, _| {
            d.child(format!("モデルを読み込んでいます… {}秒", started.elapsed().as_secs()))
        }))
        .child(div().h(px(4.)).w_full().relative().overflow_hidden().rounded_full().bg(rgba(veil(0x1a))).child(
            div().absolute().top_0().h_full().w(gpui::relative(0.3)).rounded_full().bg(rgb(current().accent)).with_animation(
                "loading-bar",
                Animation::new(Duration::from_millis(1400)).repeat(),
                |d, t| d.left(gpui::relative(t * 1.3 - 0.3)),
            ),
        ))
        .child(div().text_color(rgb(muted())).child(note))
}
