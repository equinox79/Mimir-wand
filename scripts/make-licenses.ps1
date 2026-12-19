# THIRD_PARTY_LICENSES.txt を作り直す。依存を変えたら実行する。
#   pwsh scripts/make-licenses.ps1
$ErrorActionPreference = 'Stop'
# cargo の出力は UTF-8。日本語の端末の初期設定（Shift-JIS）のまま読むと、JSON が壊れる
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
$target = 'x86_64-pc-windows-msvc'

$meta = cargo metadata --offline --format-version 1 --filter-platform $target | ConvertFrom-Json
$used = @{}
foreach ($line in (cargo tree --offline -e normal --target $target --prefix none -f '{p}')) {
    $p = $line -split ' '
    $used["$($p[0]) $($p[1])"] = $true
}
$packages = $meta.packages |
    Where-Object { $used.ContainsKey("$($_.name) v$($_.version)") -and $_.name -notin 'mimir-wand', 'mgc' } |
    Sort-Object name, version

$bad = $packages | Where-Object { -not $_.license -or $_.license -match '(?<!L)GPL|SSPL|BUSL' }
if ($bad) { throw "配布できるか確認が必要: $(($bad | ForEach-Object { "$($_.name) $($_.license)" }) -join ', ')" }

# Windows では、シンボリックリンクが「リンク先の相対パスだけを書いたファイル」になることがある
function Read-LicenseFile([string]$path) {
    $text = (Get-Content -LiteralPath $path -Raw) -replace "`r`n", "`n"
    if ($text.Length -lt 200 -and $text.Trim() -notmatch "`n") {
        $linked = Join-Path (Split-Path $path -Parent) $text.Trim()
        if (Test-Path -LiteralPath $linked -PathType Leaf) { return Read-LicenseFile $linked }
    }
    $text.Trim()
}

$texts = [ordered]@{}   # 本文 → それを使うライブラリ
$missing = @()
foreach ($pkg in $packages) {
    $dir = Split-Path $pkg.manifest_path -Parent
    $files = @(Get-ChildItem -LiteralPath $dir -File | Where-Object Name -match '^(LICEN[SC]E|COPYING|NOTICE|UNLICENSE|COPYRIGHT)' | Sort-Object Name)
    if (-not $files) { $missing += $pkg; continue }
    foreach ($f in $files) {
        $body = Read-LicenseFile $f.FullName
        if (-not $texts.Contains($body)) { $texts[$body] = [System.Collections.Generic.List[string]]::new() }
        $texts[$body].Add("$($pkg.name) $($pkg.version)")
    }
}

# 本文を同梱していないライブラリ向けの標準の本文
$apache = $texts.Keys | Where-Object { $_ -match '^\s*Apache License' -and $_ -match 'END OF TERMS AND CONDITIONS' } | Select-Object -First 1
if (-not $apache) { throw 'Apache-2.0 の本文が見つかりません' }
$mit = ((Get-Content LICENSE -Raw) -replace "`r`n", "`n") -replace '(?s)^.*?(?=Permission is hereby granted)', ''

$sep = '=' * 78
$out = [System.Text.StringBuilder]::new()
[void]$out.AppendLine("Mimir-wand が使っているソフトウェアとデータのライセンス表記`n")
[void]$out.AppendLine("$sep`n撮影地の市区町村データ`n$sep`n日本:`n「国土数値情報（行政区域データ）」（国土交通省）を加工して作成（CC BY 4.0）`nhttps://nlftp.mlit.go.jp/ksj/gml/datalist/KsjTmplt-N03-2026.html`nhttps://creativecommons.org/licenses/by/4.0/`n`nアジア・ロシア極東・オセアニア（日本を除く）:`n© OpenStreetMap contributors。このデータは Open Database License (ODbL) 1.0 で提供します。`nhttps://www.openstreetmap.org/copyright`nhttps://opendatacommons.org/licenses/odbl/1-0/`n`n加工内容: 境界の抽出、形の簡略化、座標の丸め、検索用の索引の付与`n")
[void]$out.AppendLine("$sep`nライブラリの一覧（$($packages.Count) 個）`n$sep")
foreach ($pkg in $packages) {
    [void]$out.AppendLine("$($pkg.name) $($pkg.version) — $($pkg.license)$(if ($pkg.repository) { " — $($pkg.repository)" })")
}
[void]$out.AppendLine()
foreach ($body in $texts.Keys) {
    [void]$out.AppendLine("$sep`n対象: $(($texts[$body] | Sort-Object -Unique) -join ', ')`n$sep`n$body`n")
}
if ($missing) {
    [void]$out.AppendLine("$sep`n本文を同梱していないライブラリ（下の標準の本文が適用される）`n$sep")
    foreach ($pkg in $missing) {
        [void]$out.AppendLine("$($pkg.name) $($pkg.version) — $($pkg.license) — 著作者: $($pkg.authors -join ', ')")
    }
    [void]$out.AppendLine("`n--- MIT License ---`n$mit`n--- Apache License 2.0 ---`n$apache")
}
[IO.File]::WriteAllText((Join-Path $root 'THIRD_PARTY_LICENSES.txt'), ($out.ToString() -replace "`r`n", "`n"))
"ライブラリ $($packages.Count) 個、本文 $($texts.Count) 種類、本文なし $($missing.Count) 個"
# 本文がなく、MIT でも Apache-2.0 でもないものは手で確かめる
$missing | Where-Object { $_.license -notmatch 'MIT|Apache' } | ForEach-Object { "要確認: $($_.name) $($_.license)" }
