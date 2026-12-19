// リリースビルドではコンソール窓を出さない
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agy;
mod archive;
mod builtin;
mod checks;
mod exif;
mod mark;
mod claude;
mod naming;
mod office;
mod panels;
mod record;
mod render;
mod rich;
mod settings;
mod shell;
mod text_input;
mod theme;
mod update;
mod view;

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    App, Bounds, Pixels, Point, Context, Entity, FocusHandle, Focusable, Image, ImageFormat, KeyDownEvent, SharedString, Window,
    WindowBounds, WindowOptions, prelude::*, px, size,
};
use gpui_platform::application;

use crate::naming::{Candidate, Fields, Record};
use crate::settings::Settings;
use text_input::{InputEvent, TextInput};

enum State {
    Waiting,
    Analyzing,
    Ready,
    Renamed,
    Skipped,
    Failed(String),
}

struct Item {
    path: PathBuf,
    state: State,
    fields: Fields,
    candidates: Vec<Candidate>,
    chosen: usize,
    size: u64,
    /// このファイルだけ別のもので読み直すとき
    reader: Option<naming::Reader>,
    /// 機密らしいので、クラウドに送る前に止めたもの
    held: Option<naming::Reader>,
    /// 利用者が確かめたので、次の1回は止めない
    allow_sensitive: bool,
    /// 今の案を出したもの
    read_by: String,
}

struct Preview {
    path: PathBuf,
    page: u32,
    pages: u32,
    image: Option<Arc<Image>>,
    text: SharedString,
    /// Markdown と HTML を整形したもの
    rich: Option<Arc<Vec<rich::Block>>>,
    /// コード（整形しないとき）の色分け
    marks: Arc<Vec<(std::ops::Range<usize>, rich::Token)>>,
    /// PDF のページの文字の位置（画像に色を重ねる）
    layout: Option<Arc<mark::Layout>>,
}

/// 設定画面のタブ
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Reading,
    Rules,
    Look,
    App,
}

struct Renamer {
    items: Vec<Item>,
    current: usize,
    name_input: Entity<TextInput>,
    preview: Option<Preview>,
    /// プレビューの拡大率（1 は全体表示）と、中央からのずれ
    zoom: f32,
    /// Markdown と HTML を、整形せずに元の文字で見る
    show_source: bool,
    pan: (f32, f32),
    drag: Option<Point<Pixels>>,
    /// 解析のスレッドが動いているか（1件ずつ順に読む）
    busy: bool,
    /// モデルを読み込んでいる間の、始めた時刻と前回の秒数
    loading: Option<(std::time::Instant, Option<u32>)>,
    /// 一覧をクリアするたびに増やす。クリア前に始めた解析の結果は捨てる
    generation: u32,
    undo: Vec<(usize, Record)>,
    message: String,
    focus: FocusHandle,
    settings: Settings,
    settings_open: bool,
    tab: Tab,
    /// ウィザードの何枚目か（出していなければ None）
    wizard: Option<u8>,
    /// ウィザードを開く前の設定（やめるときに戻す）
    before_wizard: Option<Settings>,
    agy_models: Result<Vec<String>, String>,
    /// 内蔵モデルのダウンロード中の進み具合
    download: Option<Arc<builtin::Progress>>,
    download_error: String,
    /// 読み直し方の一覧を開いているか
    reread_open: bool,
    url_input: Entity<TextInput>,
    rule_input: Entity<TextInput>,
    /// Ollama に入っているモデル（取れなければ理由）
    models: Result<Vec<(String, bool)>, String>,
    /// 右クリックメニューに登録されているか（設定画面を開くときに調べる）
    registered: bool,
    /// 記録の件数（設定画面を開くときに数える）
    records: usize,
    /// 記録を消すボタンを1回押した状態
    confirm_clear: bool,
    /// 見つかった新しい版
    update: Option<update::Update>,
    /// 更新の確認や取得の様子（設定画面に出す）
    update_note: String,
    /// 確認か取得の途中
    updating: bool,
}

fn file_name(p: &std::path::Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn stem(p: &std::path::Path) -> String {
    archive::split_name(p).0
}

/// フォルダが渡されたら、直下のファイルにする（中のフォルダは見ない）
fn expand(path: PathBuf) -> Vec<PathBuf> {
    const MAX: usize = 500;
    if !path.is_dir() {
        return vec![path];
    }
    let Ok(entries) = std::fs::read_dir(&path) else { return Vec::new() };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && !file_name(p).starts_with('.') && !file_name(p).eq_ignore_ascii_case("desktop.ini"))
        .collect();
    files.sort();
    files.truncate(MAX);
    files
}

/// 決めた内容を記録する（item.path は改名する前の場所）。記録できなくても改名は続ける
fn remember(settings: &Settings, action: record::Action, item: &Item, result: Option<String>) {
    if !settings.record {
        return;
    }
    let seen = record::Seen {
        path: &item.path,
        model: &item.read_by,
        fields: &item.fields,
        candidates: &item.candidates,
        chosen: item.chosen,
    };
    if let Err(e) = record::append(&record::path(), &record::Decision::new(action, seen, result)) {
        eprintln!("記録できません: {e:#}");
    }
}

impl Renamer {
    fn new(paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name_input = cx.new(|cx| TextInput::new("新しい名前（拡張子なし）", "", cx));
        cx.subscribe_in(&name_input, window, |this, _, event, window, cx| {
            if let InputEvent::Submitted = event {
                this.apply(window, cx);
            }
        })
        .detach();
        let settings = Settings::load();
        let url_input = cx.new(|cx| TextInput::new("http://localhost:11434", &settings.ollama_url, cx));
        cx.subscribe_in(&url_input, window, |this, _, event, _, cx| {
            if let InputEvent::Submitted = event {
                this.commit_url(cx);
            }
        })
        .detach();
        let rule_input = cx.new(|cx| TextInput::new("例: 領収書の日付は、支払った日にする", "", cx));
        cx.subscribe_in(&rule_input, window, |this, _, event, _, cx| {
            if let InputEvent::Submitted = event {
                this.add_rule(cx);
            }
        })
        .detach();
        settings::set_always_on_top(window, settings.always_on_top);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut me = Self {
            items: Vec::new(),
            current: 0,
            name_input,
            preview: None,
            zoom: 1.,
            show_source: false,
            pan: (0., 0.),
            drag: None,
            busy: false,
            loading: None,
            generation: 0,
            undo: Vec::new(),
            message: String::new(),
            focus,
            settings,
            settings_open: false,
            tab: Tab::Reading,
            wizard: None,
            before_wizard: None,
            agy_models: Ok(Vec::new()),
            download: None,
            download_error: String::new(),
            reread_open: false,
            url_input,
            rule_input,
            models: Ok(Vec::new()),
            registered: false,
            update: None,
            update_note: String::new(),
            updating: false,
            records: 0,
            confirm_clear: false,
        };
        if me.settings.setup_done {
            if me.settings.check_updates && update::enabled() {
                me.check_update(true, cx);
            }
            me.check_model(paths, cx);
        } else {
            // 何で読むかを選ぶまでは、どこにも送らない
            me.open_wizard(cx);
            me.add(paths, cx);
        }
        me
    }

    /// 設定のモデルがこの PC になければ、入っているものに替えてから読み始める
    fn check_model(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.settings.engine != settings::Engine::Ollama {
            self.add(paths, cx);
            return;
        }
        let url = self.settings.ollama_url.clone();
        let task = cx.background_executor().spawn(async move { naming::list_models(&url) });
        cx.spawn(async move |this, cx| {
            let models = task.await;
            this.update(cx, |this, cx| {
                let names = models.map(|m| m.into_iter().map(|(name, _)| name).collect::<Vec<_>>());
                if let Some(model) = names.ok().and_then(|m| naming::pick_model(&m, &this.settings.model)) {
                    this.message = format!("{} がないので、{} を使います（設定で変えられます）", this.settings.model, model);
                    this.settings.model = model;
                    this.settings.save();
                }
                this.add(paths, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn add(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let first = self.items.is_empty();
        for path in paths.into_iter().flat_map(expand) {
            if path.is_file() && !self.items.iter().any(|i| i.path == path) {
                let size = std::fs::metadata(&path).map_or(0, |m| m.len());
                self.items.push(Item { path, state: State::Waiting, fields: Fields::default(), candidates: Vec::new(), chosen: 0, size, reader: None, held: None, allow_sensitive: false, read_by: String::new() });
            }
        }
        if first && !self.items.is_empty() {
            self.select(0, cx);
        }
        self.analyze_next(cx);
    }

    fn analyze_next(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.wizard.is_some() {
            return;
        }
        let Some(ix) = self.items.iter().position(|i| matches!(i.state, State::Waiting)) else {
            return;
        };
        self.busy = true;
        self.items[ix].state = State::Analyzing;
        let path = self.items[ix].path.clone();
        let reader = self.items[ix].reader.take().unwrap_or_else(|| self.settings.reader());
        let read_by = reader.label();
        let item = &mut self.items[ix];
        item.held = None;
        let policy = naming::Policy { rules: self.settings.rules.clone(), allow_sensitive: std::mem::take(&mut item.allow_sensitive) };
        let used = reader.clone();
        let check = reader.clone();
        let needs_load = cx.background_executor().spawn(async move { naming::needs_load(&check) });
        let target = reader.clone();
        let speed_key = read_by.clone();
        let reading = async move {
            let content = naming::read_content(&path)?;
            let fields = naming::ask(&stem(&path), &content, &reader, &policy)?;
            let mut candidates = naming::candidates(&fields);
            // 日付と組織名が本文にあるかを確かめる
            checks::verify(&fields, &mut candidates, &stem(&path), &content.text);
            anyhow::Ok((fields, candidates))
        };
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let mut loaded = Ok(());
            if needs_load.await {
                let started = std::time::Instant::now();
                this.update(cx, |this, cx| {
                    this.loading = Some((started, this.settings.load_secs.get(&speed_key).copied()));
                    cx.notify();
                })
                .ok();
                loaded = cx.background_executor().spawn(async move { naming::load(&target) }).await;
                let ok = loaded.is_ok();
                this.update(cx, |this, cx| {
                    this.loading = None;
                    // ウィザードの途中は、設定を保存しない
                    if ok && this.wizard.is_none() {
                        this.settings.load_secs.insert(speed_key, started.elapsed().as_secs_f32().ceil() as u32);
                        this.settings.save();
                    }
                    cx.notify();
                })
                .ok();
            }
            let result = match loaded {
                Ok(()) => cx.background_executor().spawn(reading).await,
                Err(e) => Err(e),
            };
            this.update(cx, |this, cx| {
                this.busy = false;
                if this.generation != generation {
                    this.analyze_next(cx);
                    return;
                }
                let item = &mut this.items[ix];
                if result.as_ref().is_err_and(|e| e.is::<naming::Held>()) {
                    item.held = Some(used);
                }
                match result {
                    Ok((fields, candidates)) => {
                        item.candidates = candidates;
                        item.fields = fields;
                        item.chosen = 0;
                        item.read_by = read_by;
                        item.state = if item.candidates.is_empty() {
                            State::Failed("中身から名前を決められませんでした".into())
                        } else {
                            State::Ready
                        };
                    }
                    // 読み直しに失敗したときは、前の案を残す
                    Err(e) if !item.candidates.is_empty() => {
                        item.state = State::Ready;
                        this.message = format!("{:#}", e);
                    }
                    Err(e) => item.state = State::Failed(format!("{:#}", e)),
                }
                if ix == this.current {
                    this.fill_input(cx);
                }
                this.analyze_next(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix >= self.items.len() {
            return;
        }
        self.current = ix;
        self.reread_open = false;
        self.fill_input(cx);
        self.load_preview(0, cx);
        cx.notify();
    }

    fn fill_input(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.items.get(self.current) else { return };
        let text = item.candidates.get(item.chosen).map(|c| c.stem.clone()).unwrap_or_default();
        self.name_input.update(cx, |input, cx| input.set_text(&text, cx));
    }

    fn load_preview(&mut self, page: u32, cx: &mut Context<Self>) {
        let Some(item) = self.items.get(self.current) else { return };
        let path = item.path.clone();
        self.preview = None;
        self.reset_zoom();
        // 表示の切り替えは、ファイルを移ったら戻す
        if page == 0 {
            self.show_source = false;
        }
        let p = path.clone();
        let task = cx.background_executor().spawn(async move {
            let e = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let (mut image, mut text, mut pages) = (None, String::new(), 1);
            if e == "pdf" {
                if let Ok((png, n)) = naming::render_pdf_page(&p, page, 1800) {
                    image = Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)));
                    pages = n;
                }
                text = naming::preview_text(&p).unwrap_or_default();
            } else if matches!(e.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp") {
                if let Ok(data) = std::fs::read(&p) {
                    // 写真の向きを直し、大きすぎるものは縮める。作り直せなければそのまま表示する
                    let (format, bytes) = match claude::shrink(&data, 2400) {
                        Ok(jpeg) if e != "png" => (ImageFormat::Jpeg, jpeg),
                        _ => (
                            match e.as_str() {
                                "png" => ImageFormat::Png,
                                "webp" => ImageFormat::Webp,
                                "bmp" => ImageFormat::Bmp,
                                _ => ImageFormat::Jpeg,
                            },
                            data,
                        ),
                    };
                    image = Some(Arc::new(Image::from_bytes(format, bytes)));
                }
            } else if !office::is_office(&e) {
                text = naming::preview_text(&p).unwrap_or_default();
            }
            // Word・Excel・PowerPoint は、見出しや表の並びと、その文字だけの版の両方を持つ
            let mut sheets = office::is_office(&e).then(|| office::blocks(&p).ok()).flatten();
            if let Some(found) = &sheets {
                text = office::plain(found);
            }
            let rich = match e.as_str() {
                _ if sheets.is_some() => sheets.take(),
                _ if text.is_empty() => None,
                "md" | "markdown" => Some(rich::markdown(&text)),
                "html" | "htm" => Some(rich::html(&text)),
                _ => None,
            };
            // 中身のない整形結果（スクリプトだけの HTML など）は元の文字を出す
            let rich = rich.filter(|b| !b.is_empty()).map(Arc::new);
            let marks = Arc::new(rich::highlight(&e, &text));
            let layout = if e == "pdf" { naming::pdf_layout(&p, page).map(Arc::new) } else { None };
            Preview { path: p, page, pages, image, text: text.into(), rich, marks, layout }
        });
        cx.spawn(async move |this, cx| {
            let preview = task.await;
            this.update(cx, |this, cx| {
                // 読んでいる間にほかのファイルへ移っていたら捨てる
                if this.items.get(this.current).is_some_and(|i| i.path == preview.path) {
                    this.preview = Some(preview);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn choose(&mut self, n: usize, cx: &mut Context<Self>) {
        if let Some(item) = self.items.get_mut(self.current) {
            if n < item.candidates.len() {
                item.chosen = n;
                self.fill_input(cx);
                cx.notify();
            }
        }
    }

    /// まだ決めていない次のファイルへ
    fn advance(&mut self, cx: &mut Context<Self>) {
        let n = self.items.len();
        let open = |s: &State| matches!(s, State::Waiting | State::Analyzing | State::Ready);
        if let Some(ix) = (1..n).map(|d| (self.current + d) % n).find(|&i| open(&self.items[i].state)) {
            self.select(ix, cx);
        }
        cx.notify();
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name_input.read(cx).text().to_string();
        let Some(item) = self.items.get_mut(self.current) else { return };
        if !matches!(item.state, State::Ready | State::Failed(_) | State::Skipped) {
            return;
        }
        match naming::rename(&item.path, &name) {
            Ok(rec) => {
                remember(&self.settings, record::Action::Renamed, item, Some(stem(&rec.to)));
                self.message = format!("改名しました: {}（Ctrl+Z で元に戻せます）", file_name(&rec.to));
                item.path = rec.to.clone();
                item.state = State::Renamed;
                self.undo.push((self.current, rec));
                window.focus(&self.focus, cx);
                self.advance(cx);
            }
            Err(e) => self.message = format!("{:#}", e),
        }
        cx.notify();
    }

    fn skip(&mut self, cx: &mut Context<Self>) {
        if let Some(item) = self.items.get_mut(self.current) {
            if matches!(item.state, State::Ready | State::Failed(_)) {
                item.state = State::Skipped;
                remember(&self.settings, record::Action::Skipped, item, None);
            }
        }
        self.advance(cx);
    }

    /// 案がそろっているものを、選んでいる案でまとめて改名する（確度 70 以上だけ）
    fn apply_all(&mut self, cx: &mut Context<Self>) {
        let mut done = 0;
        let min = self.settings.min_score;
        for ix in 0..self.items.len() {
            let item = &mut self.items[ix];
            let Some(c) = item.candidates.get(item.chosen).filter(|c| matches!(item.state, State::Ready) && c.score >= min) else {
                continue;
            };
            match naming::rename(&item.path, &c.stem) {
                Ok(rec) => {
                    remember(&self.settings, record::Action::RenamedAll, item, Some(stem(&rec.to)));
                    item.path = rec.to.clone();
                    item.state = State::Renamed;
                    self.undo.push((ix, rec));
                    done += 1;
                }
                Err(e) => item.state = State::Failed(format!("{:#}", e)),
            }
        }
        self.message = format!("{} 件を改名しました（確度 {}% 未満は残しています）", done, min);
        cx.notify();
    }

    fn undo_last(&mut self, cx: &mut Context<Self>) {
        let Some((ix, rec)) = self.undo.pop() else { return };
        match naming::undo(&rec) {
            Ok(()) => {
                self.items[ix].path = rec.from.clone();
                remember(&self.settings, record::Action::Undone, &self.items[ix], Some(stem(&rec.to)));
                self.items[ix].state = State::Ready;
                self.message = format!("元に戻しました: {}", file_name(&rec.from));
                self.select(ix, cx);
            }
            Err(e) => self.message = format!("{:#}", e),
        }
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.wizard.is_some() {
            return;
        }
        if self.settings_open {
            if event.keystroke.key == "escape" {
                self.close_settings(window, cx);
            }
            return;
        }
        // 入力欄で打っているあいだは、文字のキーを横取りしない
        if self.name_input.focus_handle(cx).is_focused(window) {
            if event.keystroke.key == "escape" {
                window.focus(&self.focus, cx);
                cx.notify();
            }
            return;
        }
        match event.keystroke.key.as_str() {
            "enter" => self.apply(window, cx),
            "s" => self.skip(cx),
            "z" if event.keystroke.modifiers.control => self.undo_last(cx),
            "1" => self.choose(0, cx),
            "2" => self.choose(1, cx),
            "3" => self.choose(2, cx),
            "," if event.keystroke.modifiers.control => self.open_settings(cx),
            "escape" if self.reread_open => self.toggle_reread(cx),
            "left" => self.turn_page(-1, cx),
            "right" => self.turn_page(1, cx),
            "+" | ";" | "=" => self.set_zoom(self.zoom * 1.5, cx),
            "-" => self.set_zoom(self.zoom / 1.5, cx),
            "0" => self.set_zoom(1., cx),
            "o" => {
                if let Some(item) = self.items.get(self.current) {
                    cx.open_with_system(&item.path);
                }
            }
            "up" => self.select(self.current.saturating_sub(1), cx),
            "down" => self.select(self.current + 1, cx),
            "escape" => cx.quit(),
            _ => {}
        }
    }

    fn clear_records(&mut self, cx: &mut Context<Self>) {
        if !self.confirm_clear {
            self.confirm_clear = true;
        } else {
            self.confirm_clear = false;
            if let Err(e) = record::clear(&record::path()) {
                self.message = format!("{:#}", e);
            }
            self.records = record::count(&record::path());
        }
        cx.notify();
    }

    fn toggle_reread(&mut self, cx: &mut Context<Self>) {
        self.reread_open = !self.reread_open;
        if self.reread_open {
            self.load_models(cx);
            if agy::available() {
                self.load_agy_models(cx);
            }
        }
        cx.notify();
    }

    /// 表示中のファイルだけを、指定のもので読み直す（設定は変えない）
    fn reread(&mut self, reader: naming::Reader, cx: &mut Context<Self>) {
        self.reread_open = false;
        let Some(item) = self.items.get_mut(self.current) else { return };
        if !matches!(item.state, State::Ready | State::Failed(_) | State::Skipped) {
            return;
        }
        item.reader = Some(reader);
        item.state = State::Waiting;
        self.message.clear();
        self.analyze_next(cx);
        cx.notify();
    }

    /// 止めたファイルを、確かめたうえで送る
    fn send_anyway(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.items.get_mut(self.current) else { return };
        let Some(reader) = item.held.take() else { return };
        item.reader = Some(reader);
        item.allow_sensitive = true;
        item.state = State::Waiting;
        self.message.clear();
        self.analyze_next(cx);
        cx.notify();
    }

    /// 文章のルールを足す
    fn add_rule(&mut self, cx: &mut Context<Self>) {
        let rule = self.rule_input.read(cx).text().trim().to_string();
        if !rule.is_empty() && !self.settings.rules.contains(&rule) {
            self.change(cx, |s| s.rules.push(rule));
            self.rule_input.update(cx, |input, cx| input.set_text("", cx));
        }
    }

    /// exe だけを配っても表記が付いていくように、中に持っていて開くときに書き出す
    fn show_licenses(&mut self, cx: &mut Context<Self>) {
        const OWN: &str = include_str!("../LICENSE");
        const OTHERS: &str = include_str!("../THIRD_PARTY_LICENSES.txt");
        let path = std::env::temp_dir().join("mimir-wand-licenses.txt");
        match std::fs::write(&path, format!("Mimir-wand\n\n{OWN}\n\n{OTHERS}")) {
            Ok(()) => cx.open_with_system(&path),
            Err(e) => self.message = format!("{e}"),
        }
    }

    /// 一覧を空にする（ファイルは消さない）。一覧の外になるので、元に戻す操作も忘れる
    fn clear_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.generation += 1;
        self.items.clear();
        self.undo.clear();
        self.current = 0;
        self.preview = None;
        self.message.clear();
        self.name_input.update(cx, |input, cx| input.set_text("", cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn reset_zoom(&mut self) {
        self.zoom = 1.;
        self.pan = (0., 0.);
        self.drag = None;
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let zoom = zoom.clamp(1., 8.);
        // 中央を保ったまま拡大・縮小する
        let k = zoom / self.zoom;
        self.zoom = zoom;
        self.pan = if zoom <= 1. { (0., 0.) } else { (self.pan.0 * k, self.pan.1 * k) };
        cx.notify();
    }

    fn move_view(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        // 表示の外まで行ってしまわない範囲
        let limit = (self.zoom - 1.) * 600.;
        self.pan = ((self.pan.0 + dx).clamp(-limit, limit), (self.pan.1 + dy).clamp(-limit, limit));
        cx.notify();
    }

    fn turn_page(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Some(p) = &self.preview else { return };
        let page = (p.page as i32 + delta).clamp(0, p.pages as i32 - 1) as u32;
        if page != p.page {
            self.load_preview(page, cx);
            cx.notify();
        }
    }

    fn start_download(&mut self, cx: &mut Context<Self>) {
        if self.download.is_some() {
            return;
        }
        let model = builtin::model(&self.settings.builtin_model);
        let progress = Arc::new(builtin::Progress { total: builtin::needed(model), ..Default::default() });
        self.download = Some(progress.clone());
        self.download_error.clear();
        let worker = progress.clone();
        let task = cx.background_executor().spawn(async move { builtin::download(model, &worker).map_err(|e| format!("{:#}", e)) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                this.download = None;
                match result {
                    Ok(()) => this.retry_failed(cx),
                    Err(e) => this.download_error = e,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        // 進み具合を描き直す
        cx.spawn(async move |this, cx| {
            while matches!(
                this.update(cx, |this, cx| {
                    cx.notify();
                    this.download.is_some()
                }),
                Ok(true)
            ) {
                cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            }
        })
        .detach();
        cx.notify();
    }

    fn cancel_download(&mut self) {
        if let Some(progress) = &self.download {
            progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn open_wizard(&mut self, cx: &mut Context<Self>) {
        self.before_wizard = Some(self.settings.clone());
        self.settings_open = false;
        self.wizard = Some(0);
        self.registered = shell::is_registered();
        self.url_input.update(cx, |input, cx| input.set_text(&self.settings.ollama_url, cx));
        self.load_models(cx);
        cx.notify();
    }

    fn wizard_step(&mut self, step: u8, cx: &mut Context<Self>) {
        self.commit_url(cx);
        self.wizard = Some(step);
        self.load_models(cx);
        cx.notify();
    }

    fn finish_wizard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wizard = None;
        self.before_wizard = None;
        self.settings.setup_done = true;
        self.settings.save();
        window.focus(&self.focus, cx);
        self.retry_failed(cx);
    }

    fn cancel_wizard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.before_wizard.take() {
            self.settings = before;
            self.settings.save();
        }
        self.wizard = None;
        window.focus(&self.focus, cx);
        self.analyze_next(cx);
        cx.notify();
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_open = true;
        self.registered = shell::is_registered();
        self.records = record::count(&record::path());
        self.confirm_clear = false;
        self.url_input.update(cx, |input, cx| input.set_text(&self.settings.ollama_url, cx));
        self.load_models(cx);
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_url(cx);
        self.settings_open = false;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn load_models(&mut self, cx: &mut Context<Self>) {
        // agy の一覧は通信するので、使うときだけ
        if self.settings.engine == settings::Engine::Agy {
            self.load_agy_models(cx);
        }
        let url = self.settings.ollama_url.clone();
        let task = cx.background_executor().spawn(async move { naming::list_models(&url).map_err(|e| format!("{:#}", e)) });
        cx.spawn(async move |this, cx| {
            let models = task.await;
            this.update(cx, |this, cx| {
                this.models = models;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn load_agy_models(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_executor().spawn(async move { agy::models().map_err(|e| format!("{:#}", e)) });
        cx.spawn(async move |this, cx| {
            let models = task.await;
            this.update(cx, |this, cx| {
                this.agy_models = models;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn commit_url(&mut self, cx: &mut Context<Self>) {
        let url = self.url_input.read(cx).text().trim().to_string();
        if !url.is_empty() && url != self.settings.ollama_url {
            self.settings.ollama_url = url;
            self.settings.save();
            self.load_models(cx);
            self.retry_failed(cx);
        }
    }

    /// モデルや接続先を変えたら、失敗したものを読み直す
    fn retry_failed(&mut self, cx: &mut Context<Self>) {
        for item in &mut self.items {
            if matches!(item.state, State::Failed(_)) {
                item.state = State::Waiting;
            }
        }
        self.analyze_next(cx);
        cx.notify();
    }

    /// 新しい版を調べる。起動時の確認（quiet）は、見つかったときだけ知らせる
    fn check_update(&mut self, quiet: bool, cx: &mut Context<Self>) {
        if self.updating {
            return;
        }
        self.updating = true;
        if !quiet {
            self.update_note = "確認しています…".into();
        }
        let task = cx.background_executor().spawn(async move { update::check().map_err(|e| format!("{:#}", e)) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.updating = false;
                match result {
                    Ok(Some(found)) => {
                        this.update_note = format!("新しい版 {} があります", found.version);
                        if quiet {
                            this.message = format!("{}（設定の「動作」から更新できます）", this.update_note);
                        }
                        this.update = Some(found);
                    }
                    Ok(None) if !quiet => this.update_note = "最新の版です".into(),
                    Err(e) if !quiet => this.update_note = e,
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// 新しい版に入れ替えて、起動し直す
    fn install_update(&mut self, cx: &mut Context<Self>) {
        let Some(found) = self.update.clone() else { return };
        if self.updating || self.download.is_some() {
            return;
        }
        self.updating = true;
        self.update_note = "取得しています…".into();
        let task = cx.background_executor().spawn(async move { update::install(&found).map_err(|e| format!("{:#}", e)) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.updating = false;
                match result.and_then(|exe| std::process::Command::new(exe).arg("--updated").spawn().map_err(|e| format!("起動し直せません（{e}）"))) {
                    Ok(_) => cx.quit(),
                    Err(e) => this.update_note = e,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn toggle_shell_menu(&mut self, cx: &mut Context<Self>) {
        let result = if self.registered { shell::unregister() } else { shell::register() };
        if let Err(e) = result {
            self.message = format!("{:#}", e);
        }
        self.registered = shell::is_registered();
        cx.notify();
    }

    /// ほかの起動から届くファイルを受け取り続ける
    fn watch_inbox(inbox: shell::Inbox, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
                let Some(paths) = inbox.take() else { continue };
                let alive = this.update_in(cx, |this, window, cx| {
                    this.add(paths, cx);
                    window.activate_window();
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// 設定を変えて保存する
    fn change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings);
        self.settings.save();
        cx.notify();
    }
}

/// 原因の分かっていない異常終了（例外 0x87a、描画の DXGI の番号帯）は Rust の panic にならないので、
/// 起きた場所を crash.log に残す。例外はそのまま通す
#[cfg(windows)]
unsafe extern "system" fn on_exception(info: *mut windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS) -> i32 {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static LOGGED: AtomicUsize = AtomicUsize::new(0);
    // SAFETY: Windows が例外の間だけ有効な情報を渡す
    let record = unsafe { &*(*info).ExceptionRecord };
    if record.ExceptionCode.0 as u32 == 0x87a && LOGGED.fetch_add(1, Ordering::Relaxed) < 5 {
        let params = &record.ExceptionInformation[..(record.NumberParameters as usize).min(record.ExceptionInformation.len())];
        write_crash_log(&format!("exception 0x87a params {params:x?}"));
    }
    0 // EXCEPTION_CONTINUE_SEARCH
}

/// 異常終了の理由を残す（ファイルの中身は含まない）
fn write_crash_log(what: &str) {
    let Some(dir) = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("mimir-wand")) else { return };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("crash.log")) {
        use std::io::Write;
        let _ = writeln!(log, "{:?} {}\n{what}\n{}\n", std::time::SystemTime::now(), env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
    }
}

fn main() {
    let mut paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    // 更新して起動し直したときの印
    let after_update = paths.first().is_some_and(|p| p.as_os_str() == "--updated");
    if after_update {
        paths.remove(0);
    }
    // 画面のないアプリなので、異常終了の理由はファイルに残す（ファイルの中身は含まない）
    std::panic::set_hook(Box::new(|info| write_crash_log(&info.to_string())));
    #[cfg(windows)]
    // SAFETY: 渡す関数は、プロセスが終わるまで有効
    unsafe {
        windows::Win32::System::Diagnostics::Debug::AddVectoredExceptionHandler(0, Some(on_exception));
    }
    // agy のツール実行を止めるフックとして呼ばれた
    if paths.first().is_some_and(|p| p.as_os_str() == "--agy-gate") {
        agy::gate();
        return;
    }
    // 画面を出さずに、右クリックメニューの登録だけを行う
    let command = paths.first().and_then(|p| p.to_str());
    if let Some(command @ ("--register" | "--unregister")) = command {
        let result = if command == "--register" { shell::register() } else { shell::unregister() };
        std::process::exit(if result.is_ok() { 0 } else { 1 });
    }
    // すでに開いている窓があれば、そこへ渡して終わる。仕組みが使えないときは単独で開く
    let inbox = match shell::single_instance(&paths, after_update) {
        Ok(Some(inbox)) => Some(inbox),
        Ok(None) => return,
        Err(e) => {
            eprintln!("{e:#}");
            None
        }
    };
    update::clean_up();
    shell::sync_installed_version();
    application().run(move |cx: &mut App| {
        text_input::bind_keys(cx);
        let bounds = Bounds::centered(None, size(px(1340.), px(780.)), cx);
        theme::select(&Settings::load().theme);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // 標準のタイトルバーは出さない（移動と最小化・閉じるはヘッダーで行う）
            titlebar: Some(gpui::TitlebarOptions { title: Some("Mimir-wand".into()), appears_transparent: true, ..Default::default() }),
            window_background: gpui::WindowBackgroundAppearance::MicaBackdrop,
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            settings::apply_backdrop(window);
            cx.new(|cx| {
                if let Some(inbox) = inbox {
                    Renamer::watch_inbox(inbox, window, cx);
                }
                Renamer::new(paths.clone(), window, cx)
            })
        }).detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
    });
}
