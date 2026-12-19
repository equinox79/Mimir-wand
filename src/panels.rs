//! 画面の上に重ねるもの：設定と、初回のウィザード

use gpui::{AnyElement, Context, div, prelude::*, px, rgb, rgba};

use crate::settings::{self, Engine, Settings};
use crate::theme::{THEMES, alpha, bad, current, hairline, ink, muted, veil, warn};
use crate::naming::Reader;
use crate::view::{button, grad, icon_font, soft_shadow};
use crate::{Renamer, Tab, agy, builtin, claude};

/// クラウドを選ぶ人への注意
const CLOUD_NOTICE: &str = "Claude や agy を使うと、ご自身の利用枠（トークン）を消費します。ファイル名・本文・画像は、各ベンダー（Anthropic / Google など）に送られます。";
const LOCAL_NOTICE: &str = "送りたくない方は、この PC の中だけで動くローカルモデル（内蔵モデル・Ollama）を使いましょう。";

/// ウィザードの1枚目に出す絵
static HERO: std::sync::LazyLock<std::sync::Arc<gpui::Image>> =
    std::sync::LazyLock::new(|| std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Webp, include_bytes!("../assets/hero.webp").to_vec())));

fn ollama_name(model: &str, sees_images: bool) -> String {
    if sees_images { model.to_string() } else { format!("{model}（文章のみ）") }
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

fn label(text: impl Into<gpui::SharedString>) -> gpui::Div {
    div().text_size(px(12.)).text_color(rgb(muted())).child(text.into())
}

fn choice(id: (&'static str, usize), text: impl Into<gpui::SharedString>, on: bool) -> gpui::Stateful<gpui::Div> {
    let text: gpui::SharedString = text.into();
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_lg()
        .border_1()
        .border_color(rgba(if on { alpha(current().accent, 0xff) } else { hairline() }))
        .bg(rgba(match (on, current().is_light) {
            (true, false) => alpha(current().accent, 0x40),
            (true, true) => alpha(current().accent, 0x1a),
            (false, false) => veil(0x0d),
            // 明るいテーマの選んでいないボタンは、白い面にする
            (false, true) => alpha(current().raised, 0xff),
        }))
        .cursor_pointer()
        .hover(|s| s.opacity(0.85))
        // 中身を後から足すときは、空の行を作らない
        .when(!text.is_empty(), |d| d.child(text))
}

fn row() -> gpui::Div {
    div().flex().items_center().justify_between().gap_3()
}

/// 設定の見出しつきの枠
fn section(heading: &'static str) -> gpui::Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap_3()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(rgba(hairline()))
        .bg(rgba(veil(0x08)))
        .child(div().text_size(px(12.)).font_weight(gpui::FontWeight::BOLD).text_color(rgb(muted())).child(heading))
}

/// 設定の1項目：左に名前と説明、右に操作
fn item(name: &'static str, note: &'static str, control: impl IntoElement) -> gpui::Div {
    row()
        .child(div().flex_1().min_w_0().flex().flex_col().child(name).when(!note.is_empty(), |d| d.child(div().text_size(px(11.)).text_color(rgb(muted())).child(note))))
        .child(control)
}

fn toggle(id: &'static str, on: bool) -> gpui::Stateful<gpui::Div> {
    choice((id, 0), if on { "オン" } else { "オフ" }, on).w(px(56.)).flex().justify_center()
}

fn chips(items: Vec<AnyElement>) -> gpui::Div {
    // 幅が足りなければ折り返す（min_w_0 がないと、横にはみ出して見切れる）
    div().flex().flex_wrap().min_w_0().gap_2().children(items)
}

fn notice() -> gpui::Div {
    div()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(rgba(0xf59e0b66))
        .bg(rgba(0xf59e0b14))
        .flex()
        .flex_col()
        .gap_1()
        .text_size(px(12.))
        .child(div().text_color(rgb(warn())).child(CLOUD_NOTICE))
        .child(div().text_color(rgb(ink())).child(LOCAL_NOTICE))
}

/// 後ろの画面を押せないようにして、中央に板を出す
fn overlay(body: gpui::Div) -> gpui::Div {
    div()
        .absolute()
        .top(px(48.))
        .left_0()
        .right_0()
        .bottom_0()
        .occlude()
        .bg(rgba(if current().is_light { 0x0000004d } else { 0x00000099 }))
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .child(
            body.w(px(780.))
                .max_w_full()
                .max_h_full()
                .p_5()
                .rounded_xl()
                .border_1()
                .border_color(rgba(hairline()))
                // 明るいテーマは、後ろの書類が透けて見えないように不透明にする
                    .bg(if current().is_light {
                        grad(180., alpha(current().raised, 0xff), alpha(current().panel, 0xff))
                    } else {
                        grad(180., alpha(current().raised, 0xfa), alpha(current().panel, 0xfa))
                    })
                .shadow(soft_shadow())
                .flex()
                .flex_col()
                .gap_3(),
        )
}

fn title(text: &'static str) -> gpui::Div {
    div().text_size(px(16.)).font_weight(gpui::FontWeight::BOLD).child(text)
}

impl Renamer {
    fn engine_cards(&self, cx: &mut Context<Self>) -> gpui::Div {
        let cards = Engine::ALL.into_iter().enumerate().map(|(n, engine)| {
            let found = engine.available();
            let on = self.settings.engine == engine;
            let note = if found { engine.note() } else { "この PC に見つかりません" };
            choice(("engine", n), "", on)
                .flex_1()
                .min_w_0()
                .py_2()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().font_weight(gpui::FontWeight::BOLD).child(engine.label()))
                .child(div().text_size(px(11.)).text_color(rgb(if engine.cloud() && found { warn() } else { muted() })).child(note))
                .when(!found, |d| d.opacity(0.45))
                .when(found, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.change(cx, |s| s.engine = engine);
                        this.load_models(cx);
                        this.retry_failed(cx);
                    }))
                })
        });
        div().flex().gap_2().children(cards)
    }

    /// 選んでいる読み取り方の、モデルの選択
    /// このファイルを読み直すものの一覧。クラウドは雲のマークを付けて分ける
    pub(crate) fn reread_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let inner: Vec<(String, Reader)> = builtin::MODELS
            .iter()
            .filter(|m| builtin::installed(m))
            .map(|m| (m.id.to_string(), Reader::Builtin { model: m.id.to_string() }))
            .collect();
        let mut ollama: Vec<(String, Reader)> = Vec::new();
        if let Ok(models) = &self.models {
            let url = self.settings.ollama_url.clone();
            ollama.extend(models.iter().map(|(m, sees)| {
                let reader = Reader::Ollama { model: m.clone(), url: url.clone() };
                let mut text = ollama_name(m, *sees);
                if reader.is_cloud() {
                    text = format!("{text}（{}）", reader.place());
                }
                (text, reader)
            }));
        }
        let claude: Vec<(String, Reader)> = if claude::available() {
            claude::MODELS.iter().map(|m| (m.to_string(), Reader::Claude { model: m.to_string() })).collect()
        } else {
            Vec::new()
        };
        let mut agy: Vec<(String, Reader)> = Vec::new();
        if agy::available() {
            agy.push(("CLI の初期設定".to_string(), Reader::Agy { model: String::new() }));
            if let Ok(models) = &self.agy_models {
                agy.extend(models.iter().map(|m| (m.clone(), Reader::Agy { model: m.clone() })));
            }
        }
        let mut n = 0;
        let mut group = |title: &'static str, cloud: bool, items: Vec<(String, Reader)>, cx: &mut Context<Self>| {
            let list: Vec<AnyElement> = items
                .into_iter()
                .map(|(text, reader)| {
                    n += 1;
                    choice(("reread-with", n), text, false)
                        .text_size(px(12.))
                        .on_click(cx.listener(move |this, _, _, cx| this.reread(reader.clone(), cx)))
                        .into_any_element()
                })
                .collect();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .text_size(px(11.))
                        .text_color(rgb(if cloud { warn() } else { muted() }))
                        .when(cloud, |d| d.child(div().font_family(icon_font()).child("\u{e753}")))
                        .child(title),
                )
                .child(chips(list))
        };
        let has = (!inner.is_empty(), !ollama.is_empty(), !claude.is_empty(), !agy.is_empty());
        let inner = group("内蔵モデル（この PC の中）", false, inner, cx);
        // 接続先がほかの機械なら、外に送る側の見た目にする
        let away = Reader::Ollama { model: String::new(), url: self.settings.ollama_url.clone() }.is_cloud();
        let ollama = group(if away { "Ollama（接続先に送ります）" } else { "Ollama（この PC の中）" }, away, ollama, cx);
        let claude = group("Claude CLI（Anthropic に送ります・利用枠を消費）", true, claude, cx);
        let agy = group("agy（Google などに送ります・利用枠を消費）", true, agy, cx);
        div()
            .id("reread-menu")
            .flex_none()
            .max_h(px(260.))
            .overflow_y_scroll()
            .mx_4()
            .mb_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(rgba(hairline()))
            .bg(rgba(veil(0x0a)))
            .flex()
            .flex_col()
            .gap_3()
            .when(has.0, |d| d.child(inner))
            .when(!has.0, |d| d.child(label("内蔵モデル: まだダウンロードされていません（設定の「読み取り」から入れられます）")))
            .when(has.1, |d| d.child(ollama))
            .when(has.2, |d| d.child(claude))
            .when(has.3, |d| d.child(agy))
            .when(has == (false, false, false, false), |d| d.child(label("使えるものがありません。設定の「読み取り」を確かめてください")))
    }

    fn builtin_picker(&self, cx: &mut Context<Self>) -> gpui::Div {
        let selected = builtin::model(&self.settings.builtin_model);
        let busy = self.download.is_some();
        let list = builtin::MODELS
            .iter()
            .enumerate()
            .map(|(n, m)| {
                let size = m.weights.size + m.projector.size;
                let state = if builtin::installed(m) { "ダウンロード済み".to_string() } else { gb(size) };
                choice(("builtin-model", n), "", m.id == selected.id)
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(m.label)
                    .child(label(format!("{state}・{}", m.note)))
                    .when(!busy, |d| {
                        d.on_click(cx.listener(move |this, _, _, cx| {
                            this.download_error.clear();
                            this.change(cx, |s| s.builtin_model = m.id.to_string());
                            this.retry_failed(cx);
                        }))
                    })
                    .into_any_element()
            })
            .collect();
        let action = match &self.download {
            Some(p) => {
                let done = p.done.load(std::sync::atomic::Ordering::Relaxed).min(p.total);
                let ratio = if p.total == 0 { 0. } else { done as f32 / p.total as f32 };
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().h(px(6.)).rounded_full().bg(rgba(veil(0x1a))).child(div().h_full().w(gpui::relative(ratio)).rounded_full().bg(rgb(current().accent))))
                    .child(
                        row()
                            .child(label(format!("ダウンロード中　{} / {}（画面を閉じても続きます）", gb(done), gb(p.total))))
                            .child(choice(("download-cancel", 0), "中止", false).on_click(cx.listener(|this, _, _, _| this.cancel_download()))),
                    )
            }
            None if builtin::installed(selected) => div().child(label("使えます。読み取りはこの PC の中だけで行います")),
            None => div().flex().child(
                button("download", "ダウンロードする", true).on_click(cx.listener(|this, _, _, cx| this.start_download(cx))),
            ),
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(label("内蔵モデル（ほかに何も入れずに使えます）"))
            .child(chips(list))
            .child(label(format!(
                "ダウンロード元: huggingface.co（モデル、Apache-2.0）と github.com（llama.cpp、MIT）。残り {}。置き場: {}",
                gb(builtin::needed(selected)),
                builtin::models_dir().display()
            )))
            .when(std::env::var_os("MIMIR_WAND_MODELS").is_some() && !builtin::models_dir().is_dir(), |d| {
                d.child(div().text_size(px(12.)).text_color(rgb(warn())).child("MIMIR_WAND_MODELS のフォルダがありません（ドライブを確かめてください。ダウンロードすると作ります）"))
            })
            .child(action)
            .when(!self.download_error.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(rgb(bad())).child(self.download_error.clone())))
    }

    fn model_picker(&self, cx: &mut Context<Self>) -> gpui::Div {
        let s = &self.settings;
        match s.engine {
            Engine::Builtin => self.builtin_picker(cx),
            Engine::Ollama => {
                let models = match &self.models {
                    Ok(list) if list.is_empty() => vec![label("モデルがありません。下のコマンドで入れてから「再確認」を押してください").into_any_element()],
                    Ok(list) => list
                        .iter()
                        .enumerate()
                        .map(|(n, (m, sees))| {
                            let name = m.clone();
                            choice(("model", n), ollama_name(m, *sees), *m == s.model)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.change(cx, |s| s.model = name.clone());
                                    this.retry_failed(cx);
                                }))
                                .into_any_element()
                        })
                        .collect(),
                    Err(e) => vec![div().text_color(rgb(bad())).child(e.clone()).into_any_element()],
                };
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label("「文章のみ」のモデルは、画像やスキャンした書類を読めません"))
                    .child(chips(models))
                    .when(!matches!(&self.models, Ok(list) if !list.is_empty()), |d| {
                        d.child(label("Ollama を https://ollama.com から入れて起動し、ollama pull qwen3.5:9b を実行します"))
                    })
                    .child(label("接続先（Enter で反映）"))
                    .child(row().child(div().flex_1().child(self.url_input.clone())).child(choice(("recheck", 0), "再確認", false).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.commit_url(cx);
                            this.load_models(cx);
                        },
                    ))))
            }
            Engine::Claude => {
                let list = claude::MODELS
                    .into_iter()
                    .enumerate()
                    .map(|(n, m)| {
                        choice(("claude-model", n), m, m == s.claude_model)
                            .on_click(cx.listener(move |this, _, _, cx| this.change(cx, |s| s.claude_model = m.to_string())))
                            .into_any_element()
                    })
                    .collect();
                div().flex().flex_col().gap_2().child(label("Claude のモデル")).child(chips(list))
            }
            Engine::Agy => {
                let mut list = vec![String::new()];
                if let Ok(models) = &self.agy_models {
                    list.extend(models.iter().cloned());
                }
                let list = list
                    .into_iter()
                    .enumerate()
                    .map(|(n, m)| {
                        let text = if m.is_empty() { "CLI の初期設定".to_string() } else { m.clone() };
                        choice(("agy-model", n), text, m == s.agy_model)
                            .text_size(px(12.))
                            .on_click(cx.listener(move |this, _, _, cx| this.change(cx, |s| s.agy_model = m.clone())))
                            .into_any_element()
                    })
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label("agy のモデル"))
                    .child(div().id("agy-models").max_h(px(240.)).overflow_y_scroll().child(chips(list)))
                    .when_some(self.agy_models.as_ref().err(), |d, e| d.child(div().text_size(px(12.)).text_color(rgb(bad())).child(e.clone())))
                    .child(label("agy はやり取りの履歴を、この PC に保存します（agy conversations で削除できます）"))
            }
        }
    }

    fn menu_row(&self, cx: &mut Context<Self>) -> gpui::Div {
        let text = if self.registered { "登録済み（解除する）" } else { "登録する" };
        item("右クリックメニュー", "ファイルの右クリックから開けるようにします", choice(("menu", 0), text, self.registered).on_click(cx.listener(|this, _, _, cx| this.toggle_shell_menu(cx))))
    }

    fn record_toggle(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        toggle("record", self.settings.record).on_click(cx.listener(|this, _, _, cx| this.change(cx, |s| s.record = !s.record)))
    }

    fn update_rows(&self, cx: &mut Context<Self>) -> gpui::Div {
        let action = if !crate::update::enabled() {
            choice(("update", 0), "配布ページを開く", false).on_click(cx.listener(|_, _, _, cx| cx.open_url(crate::update::PAGE)))
        } else if let Some(found) = &self.update {
            choice(("update", 0), format!("{} に更新して起動し直す", found.version), true).on_click(cx.listener(|this, _, _, cx| this.install_update(cx)))
        } else {
            choice(("update", 0), "更新を確認", false).on_click(cx.listener(|this, _, _, cx| this.check_update(false, cx)))
        };
        let auto = self.settings.check_updates;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(item("更新", concat!("今の版は ", env!("CARGO_PKG_VERSION")), action))
            .when(crate::update::enabled(), |d| {
                d.child(item("起動時に新しい版を確認する", "GitHub に接続します", toggle("update-auto", auto).on_click(cx.listener(|this, _, _, cx| this.change(cx, |s| s.check_updates = !s.check_updates)))))
            })
            .when(!self.update_note.is_empty(), |d| d.child(label(self.update_note.clone())))
    }

    pub(crate) fn settings_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &self.settings;
        let version = label(format!("Mimir-wand {}", env!("CARGO_PKG_VERSION")));
        let tabs = [(Tab::Reading, "読み取り"), (Tab::Rules, "ルール"), (Tab::Look, "見た目"), (Tab::App, "動作")];
        let tabs: Vec<_> = tabs.into_iter().enumerate().map(|(n, (tab, text))| {
            choice(("tab", n), text, self.tab == tab).on_click(cx.listener(move |this, _, _, cx| {
                this.tab = tab;
                cx.notify();
            }))
        }).collect();
        let stepper = |id: (&'static str, &'static str), value: u8, apply: fn(&mut Settings, i32), cx: &mut Context<Self>| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(button(id.0, "−", false).on_click(cx.listener(move |this, _, _, cx| this.change(cx, |s| apply(s, -5)))))
                .child(div().w(px(48.)).flex().justify_center().child(format!("{}%", value)))
                .child(button(id.1, "＋", false).on_click(cx.listener(move |this, _, _, cx| this.change(cx, |s| apply(s, 5)))))
        };
        let body = match self.tab {
            Tab::Reading => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(section("読み取り方").child(self.engine_cards(cx)).when(s.engine.cloud(), |d| d.child(notice())))
                .child(section("モデル").child(self.model_picker(cx))),
            Tab::Rules => {
                let rules = s.rules.iter().enumerate().map(|(n, rule)| {
                    row()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(rgba(veil(0x0d)))
                        .child(div().flex_1().min_w_0().child(rule.clone()))
                        .child(choice(("rule-delete", n), "削除", false).text_size(px(12.)).on_click(cx.listener(move |this, _, _, cx| {
                            this.change(cx, |s| {
                                if n < s.rules.len() {
                                    s.rules.remove(n);
                                }
                            })
                        })))
                });
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        section("名前の付け方")
                            .child(label("文章で伝えます。1つずつ短く書くのがおすすめです"))
                            .child(row().child(div().flex_1().child(self.rule_input.clone())).child(choice(("rule-add", 0), "追加", false).on_click(cx.listener(|this, _, _, cx| this.add_rule(cx)))))
                            .children(rules),
                    )
                    .child(label("ルールは、内蔵モデルと Ollama にだけ伝えます（クラウドには送りません）"))
                    .child(label("効くのは、日付・種類・内容・組織名などの読み取り方です。名前の並び順は変わりません。追加したら「読み直す」で試せます"))
            }
            Tab::Look => {
                let themes = THEMES
                    .iter()
                    .enumerate()
                    .map(|(n, t)| {
                        // 色の見本の丸と名前
                        choice(("theme", n), "", t.id == current().id)
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().size(px(12.)).rounded_full().border_1().border_color(rgba(veil(0x40))).bg(grad(135., alpha(t.accent, 0xff), alpha(t.base, 0xff))))
                            .child(t.label)
                            .on_click(cx.listener(move |this, _, window: &mut gpui::Window, cx| {
                                crate::theme::select(t.id);
                                // 明暗が変わると、ウィンドウの縁と Mica も切り替える
                                settings::apply_backdrop(window);
                                this.change(cx, |s| s.theme = t.id.to_string());
                            }))
                            .into_any_element()
                    })
                    .collect();
                let opacity = stepper(("op-down", "op-up"), s.opacity, |s, d| s.opacity = (s.opacity as i32 + d).clamp(30, 100) as u8, cx);
                let mascot = toggle("mascot", s.show_mascot).on_click(cx.listener(|this, _, _, cx| this.change(cx, |s| s.show_mascot = !s.show_mascot)));
                let on_top = toggle("top", s.always_on_top).on_click(cx.listener(|this, _, window, cx| {
                    this.change(cx, |s| s.always_on_top = !s.always_on_top);
                    settings::set_always_on_top(window, this.settings.always_on_top);
                }));
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(section("色と背景").child(chips(themes)).child(item("背景の濃さ", "", opacity)))
                    .child(
                        section("表示")
                            .child(item("mimir くんを表示", "ファイルを読み込んでいないときの絵です", mascot))
                            .child(item("常に最前面に表示", "", on_top)),
                    )
            }
            Tab::App => {
                let min_score = stepper(("min-down", "min-up"), s.min_score, |s, d| s.min_score = (s.min_score as i32 + d).clamp(0, 100) as u8, cx);
                let clear = choice(("clear", 0), if self.confirm_clear { "もう一度押すと消えます".to_string() } else { format!("{} 件を消す", self.records) }, self.confirm_clear)
                    .when(self.records > 0, |d| d.on_click(cx.listener(|this, _, _, cx| this.clear_records(cx))))
                    .when(self.records == 0, |d| d.opacity(0.5));
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        section("リネーム")
                            .child(self.menu_row(cx))
                            .child(item("一括適用する最低の確度", "これより低い案は、まとめて適用しません", min_score)),
                    )
                    .child(
                        section("記録（この PC の中だけ）")
                            .child(item("決めた内容を記録", "ルールを考える材料になります", div().flex().gap_2().child(clear).child(self.record_toggle(cx)))),
                    )
                    .child(
                        section("このアプリ")
                            .child(self.update_rows(cx))
                            .child(item("はじめの設定", "", choice(("wizard", 0), "ウィザードをもう一度", false).on_click(cx.listener(|this, _, _, cx| this.open_wizard(cx)))))
                            .child(item("ライセンス", "", choice(("licenses", 0), "表示する", false).on_click(cx.listener(|this, _, _, cx| this.show_licenses(cx)))))
                            .child(label(format!("地名データ: {}", crate::exif::attribution()))),
                    )
            }
        };
        overlay(
            div()
                .child(row().child(title("設定")).child(div().flex().gap_2().children(tabs)))
                .child(div().id("settings-body").h(px(560.)).min_h_0().overflow_y_scroll().child(body))
                .child(row().child(version).child(button("done", "閉じる", true).on_click(cx.listener(|this, _, window, cx| this.close_settings(window, cx))))),
        )
    }

    pub(crate) fn wizard_panel(&self, step: u8, cx: &mut Context<Self>) -> impl IntoElement {
        let (heading, body) = match step {
            0 => (
                "1 / 3　何で読み取りますか",
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().flex_none().h(px(230.)).flex().justify_center().child(gpui::img(HERO.clone()).h_full().w_full().object_fit(gpui::ObjectFit::Contain)))
                    .child(self.engine_cards(cx))
                    .child(notice()),
            ),
            1 => (
                "2 / 3　モデルを選びます",
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.model_picker(cx))
                    .when(self.settings.engine.cloud(), |d| d.child(notice())),
            ),
            _ => (
                "3 / 3　使い方の設定",
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.menu_row(cx))
                    .child(label("ファイルを右クリックして「Mimir-wand でリネーム」を選べるようになります"))
                    .child(row().child("決めた内容を記録（この PC の中だけ）").child(self.record_toggle(cx)))
                    .child(label("あとから設定画面で変えられます。このウィザードも、もう一度開けます")),
            ),
        };
        // 初回は終わるまで閉じられない。やり直しのときは、元の設定に戻してやめられる
        let again = self.before_wizard.as_ref().is_some_and(|s| s.setup_done);
        let next = if step >= 2 { "はじめる" } else { "次へ" };
        overlay(
            div()
                .child(div().text_size(px(12.)).text_color(rgb(muted())).child("Mimir-wand のはじめの設定"))
                .child(title(heading))
                .child(body)
                .child(
                    row()
                        .child(div().flex().when(again, |d| d.child(button("wizard-cancel", "やめる", false).on_click(cx.listener(|this, _, window, cx| this.cancel_wizard(window, cx))))))
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .when(step > 0, |d| d.child(button("wizard-back", "戻る", false).on_click(cx.listener(move |this, _, _, cx| this.wizard_step(step - 1, cx)))))
                                .child(button("wizard-next", next, true).on_click(cx.listener(move |this, _, window, cx| {
                                    if step >= 2 {
                                        this.finish_wizard(window, cx);
                                    } else {
                                        this.wizard_step(step + 1, cx);
                                    }
                                }))),
                        ),
                ),
        )
    }
}
