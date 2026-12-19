## 入れ方

Windows 11、または Windows 10 1903 以降（64bit）。`-setup.exe` を実行してください（管理者権限は不要）。インストールせずに使う場合は、zip を展開して、動かさないフォルダに置きます。内蔵モデルには [Microsoft Visual C++ 再頒布可能パッケージ（x64）](https://aka.ms/vs/17/release/vc_redist.x64.exe) が必要です。`v0.2.0` 以降は、設定の「動作」→「更新を確認」で更新できます。

exe にはコード署名がないため、初回に Windows の警告（SmartScreen）が出ることがあります。`.sha256` の値で、ファイルが同じことを確かめられます。

## できること

- 右クリックメニューから起動し、ファイルの中身から名前の案を出して改名する（`Ctrl+Z` で戻せる）
- PDF・画像・Word・Excel・PowerPoint・テキスト・圧縮ファイル（zip / tar / tar.gz / tar.bz2 / lzh / gz）に対応
- 写真は撮影日と撮影地を使う（通信せずに調べる。日本は市区町村、アジア・ロシア極東・オセアニアは州や都市）
- 読み取り方を選べる: 内蔵モデル、Ollama、Claude CLI、agy CLI
- 抽出した言葉を、本文と PDF のページの上に色分けして示す
- Word・Excel・PowerPoint・Markdown・HTML の簡易プレビュー、コードの色分け
- 暗いテーマ3つ（紺・墨・藤）と、明るいテーマ2つ（白・和紙）

## 送り先について

内蔵モデルと Ollama は、この PC の中で読み取ります（Ollama の接続先をほかの機械にした場合や、`:cloud` のモデルを選んだ場合を除く）。Claude や agy を使うと、ファイル名・本文・画像が各ベンダーに送られ、ご自身の利用枠を消費します。

## 地名データ

- 日本: [「国土数値情報（行政区域データ）」（国土交通省）](https://nlftp.mlit.go.jp/ksj/gml/datalist/KsjTmplt-N03-2026.html)を加工して作成（[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/deed.ja)）
- アジア・ロシア極東・オセアニア（日本を除く）: [© OpenStreetMap contributors](https://www.openstreetmap.org/copyright)（[ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/)）


