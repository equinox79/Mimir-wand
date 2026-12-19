# Mimir-wand

![Mimir-wand — AI-Powered File Renamer](docs/images/hero.webp)

**ファイルの中身を読んで、名前を提案する Windows アプリです。**
エクスプローラーで右クリックして、提案から選んで Enter を押すだけ。AI はこの PC の中で動かせます。

**[ホームページ](https://equinox79.github.io/Mimir-wand/)** ・ [ダウンロード](https://github.com/equinox79/Mimir-wand/releases/latest)

```
scan_0042.pdf  →  20261105_請求書_事務用品代.pdf
```

![Mimir-wand の動き。ファイルの中身を読み、色で根拠を示しながら名前の案を出し、Enter で改名する](docs/images/demo.webp)

画面は実際のもの、書類の内容は架空です。

- **中身で名付けます** — PDF・画像・Office・テキストを読み、日付・組織名・種類・題名から案を3つ出します
- **写真は撮影日と撮影地で** — 撮影地は、通信せずに調べます（日本は市区町村、アジア・ロシア極東・オセアニアは州や都市）
- **勝手に改名しません** — 選んで確定するまで何も変わりません。`Ctrl+Z` で戻せます
- **送り先を選べます** — 内蔵モデルと Ollama なら、この PC の中だけ。Claude や agy も使えます

## 入手

Windows 11、または Windows 10 バージョン 1903 以降（64bit）。Windows 10 での動作は確かめていません。
1. [最新のリリース](https://github.com/equinox79/Mimir-wand/releases/latest)から `mimir-wand-（版）-windows-x64-setup.exe`（インストーラー）をダウンロードします（`Source code` はプログラムの元なので、使いません）。
2. 実行して、画面に従います。自分のユーザーだけに入り、管理者権限は要りません。インストールせずに使いたい方は、zip を展開して**あとで動かさない場所**に置きます。
3. 内蔵モデルを使う方は、[Microsoft Visual C++ 再頒布可能パッケージ（x64）](https://aka.ms/vs/17/release/vc_redist.x64.exe)を入れます（入っている PC も多くあります）。

> exe にはコード署名がないため、初回に「Windows によって PC が保護されました」と出ることがあります。「詳細情報」→「実行」で起動できます。zip と一緒に公開している SHA-256 で、ファイルが同じことを確かめられます。

## はじめ方

1. `mimir-wand.exe` を起動すると、ウィザードが開きます。
2. 読み取り方とモデルを選びます。
3. 右クリックメニューを登録します。
4. ファイルを右クリックして「Mimir-wand でリネーム」を選びます（Windows 11 では「その他のオプションを確認」の中）。

ファイルやフォルダをウィンドウにドラッグ＆ドロップしても追加できます（フォルダは直下のファイル）。exe を移動したら、右クリックメニューを登録し直してください。

## 更新

設定（`Ctrl+,`）の「動作」→「更新を確認」で新しい版を調べ、ボタンを押すと入れ替えて起動し直します。取得した zip は署名を確かめ、合わなければ入れ替えません。起動時の確認もオンにできます（初期はオフ）。

`v0.1.x` をお使いの方と、手で更新する方は、Mimir-wand を閉じてから、新しい zip の中身を同じフォルダに上書きします。設定と右クリックメニューはそのまま使えます。

## 読み取り方

| 読み取り方 | 中身が送られる先 | 用意するもの |
|---|---|---|
| 内蔵モデル | どこにも送らない | ウィザードからダウンロード（軽量 約3.4GB、高精度 約6.6GB） |
| Ollama | この PC の中（下の注意を参照） | [Ollama](https://ollama.com) と画像を読めるモデル（例: `ollama pull qwen3.5:9b`） |
| [Claude Code](https://claude.com/claude-code) | Anthropic | `claude` CLI のサインインと利用枠 |
| agy（Antigravity CLI） | Google（選ぶモデルにより、その提供元） | `agy` CLI のサインインと利用枠 |

内蔵モデルは、llama.cpp（MIT）の実行ファイルと Qwen3.5（Apache-2.0）のモデルを、github.com と huggingface.co から取得します。置き場は `%LOCALAPPDATA%\mimir-wand\models` で、環境変数 `MIMIR_WAND_MODELS` で変えられます。

ふだんと違うもので1ファイルだけ読みたいときは、「読み直す」から選びます。

## ファイルの中身がどこへ行くか

- 内蔵モデルと Ollama は、この PC の中で読みます。**ただし、Ollama の接続先をほかの機械にした場合や、`:cloud` のモデルを選んだ場合は、外に送られます。** 画面には「クラウド」か「外部サーバー」と出ます。
- **Claude や agy を使うと、ご自身の利用枠（トークン）を消費し、ファイル名・本文・画像が各ベンダーに送られます。** 送りたくない方は、ローカルモデルを使ってください。
- カード番号・パスワード・秘密鍵・マイナンバーらしい記述がある本文は、外に送る前に止めて確認します。**画像の中の文字は調べられません。** この検出は完全ではありません。
- クラウドに送る画像は縮小して、EXIF（撮影地を含む）を取り除きます。
- agy はファイル操作や Web 検索ができるエージェントなので、渡した画像1枚の読み取り以外のツールをすべて拒否して呼びます。agy はやり取りの履歴をこの PC に保存します。

開発者がファイルや利用状況を集めることはありません。新しい版の確認は、ボタンを押したとき（起動時の確認をオンにした場合は起動時も）に GitHub から版の情報を取得するだけで、ファイルの情報は送りません。

## 使い方

Word・Excel・PowerPoint（`.docx` `.xlsx` `.pptx`）は、見出し・段落・表の形で中身を確かめられます。画像・図形・グラフ・体裁は表示しません。古い `.doc` `.xls` `.ppt` は対象外です。

| キー | 動き |
|---|---|
| `Enter` | 選んでいる名前に改名 |
| `S` | スキップ |
| `1` `2` `3` | 案を選ぶ |
| `↑` `↓` | ファイルを移る |
| `←` `→` | ページを送る |
| `+` `-` `0` | プレビューの拡大率 |
| `O` | アプリで開く |
| `Ctrl+Z` | 改名を元に戻す（閉じるまで） |
| `Ctrl+,` | 設定 |
| `Esc` | 閉じる |

- **読める形式**: PDF、画像（png / jpg / webp / bmp）、docx / xlsx / pptx、テキスト類、圧縮ファイル（zip / tar / tar.gz / tar.bz2 / lzh / gz）
- **圧縮ファイル**: 展開せず、中のファイル名の一覧（単独の gz は先頭の部分）から名付けます。単独の `.bz2` は読めません
- **プレビュー**: Markdown と HTML は整形して表示します（ソース表示に切り替え可）。コードは色分けします。HTML は文章の組み立てを確かめる簡易表示で、画像・スタイル・スクリプトは使いません
- **抽出した言葉**: 日付・種別・議題・組織が本文のどこにあるかを、下のチップと同じ色（日付は青、種別は緑、議題は黄、組織は桃の淡い色）で示します。PDF はページの上にも色を重ねます（画像とスキャンした PDF には付きません）
- **色**: 設定の「見た目」で、暗い紺・墨・藤と、明るい白・和紙から選べます。背景は Windows 11 の Mica です（Windows 10 では不透明になります）
- **同じ名前があるとき**: 上書きせず `_2` を付けます
- **ルール**: 設定の「ルール」に、「領収書の日付は支払った日にする」のような文章を足せます（内蔵モデルと Ollama に伝えます）
- **裏取り**: 案の日付や組織名が本文にないときは、確度を下げて知らせます

## 手元に保存するもの

| 場所 | 内容 |
|---|---|
| `%APPDATA%\mimir-wand\settings.json` | 設定 |
| `%LOCALAPPDATA%\mimir-wand\history.jsonl` | 改名の履歴 |
| `%LOCALAPPDATA%\mimir-wand\decisions.jsonl` | 出した案と、どう決めたか（本文は含まない。設定でオフ・削除できます） |
| `%LOCALAPPDATA%\mimir-wand\runtime\`、`models\` | 内蔵モデルと実行ファイル |
| `%LOCALAPPDATA%\mimir-wand\crash.log` | 異常終了の記録 |

アンインストール: インストーラーで入れた場合は、Windows の「設定」→「アプリ」→「インストールされているアプリ」から行います。右クリックの登録は自動で外れ、モデル・設定・履歴を消すかを尋ねます。zip で使っている場合は、設定で右クリックメニューを解除してから、exe と上のフォルダを削除します。

## ビルド

```powershell
cargo build --release
```

Rust の版は `rust-toolchain.toml` で固定しています。`assets/mgc.bin` と `vendor/mgc` を含むので、このフォルダだけでビルドできます。配布用の zip は次で作ります。

```powershell
pwsh scripts/release.ps1
```

公開は GitHub Actions が行います。版を上げて `CHANGELOG.md` に書き、`v版番号` のタグを push すると、テスト・ビルド・署名・公開まで進みます（署名の鍵はリポジトリの Secrets に置きます）。

## ライセンス

[MIT License](LICENSE)。使っているライブラリの表記は [THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt) にあり、設定画面からも開けます。

地名データ（撮影地。境界を簡略化して同梱しています）:

- 日本: [「国土数値情報（行政区域データ）」（国土交通省）](https://nlftp.mlit.go.jp/ksj/gml/datalist/KsjTmplt-N03-2026.html)を加工して作成（[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/deed.ja)）
- アジア・ロシア極東・オセアニア（日本を除く）: [© OpenStreetMap contributors](https://www.openstreetmap.org/copyright)（[ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/)）

MIT ライセンスが適用されるのはプログラムです。`assets/mgc.bin` は CC BY 4.0、`assets/osm/` のデータは ODbL 1.0 です。詳細は [NOTICE](https://github.com/equinox79/Mimir-wand/blob/main/vendor/mgc/NOTICE.md)。
