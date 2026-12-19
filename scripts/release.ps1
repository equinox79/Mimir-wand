# 配布用の zip を dist\ に作る。  pwsh scripts/release.ps1
# テスト → ライセンス表記の作り直し → 手元のパスを含めないビルド → zip と SHA-256
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

function Invoke-Checked([scriptblock]$command) {
    & $command
    if ($LASTEXITCODE -ne 0) { throw "失敗しました: $command" }
}

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
Invoke-Checked { cargo test --offline }
Invoke-Checked { pwsh -NoProfile -File scripts/make-licenses.ps1 }

# exe の中に、ビルドした人のフォルダ名が残らないようにする。
# RUSTFLAGS を使うと .cargo/config.toml の指定が無効になるので、crt-static もここで指定する
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$flags = @('-C', 'target-feature=+crt-static', "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$root=mimir-wand", "--remap-path-prefix=$env:USERPROFILE=home")
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
Invoke-Checked { cargo build --release --offline --target-dir target\dist }
Remove-Item Env:CARGO_ENCODED_RUSTFLAGS

$exe = 'target\dist\release\mimir-wand.exe'
$bytes = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($exe))
if ($bytes.Contains($env:USERPROFILE)) { Write-Warning "exe に $env:USERPROFILE が残っています" }

$name = "mimir-wand-$version-windows-x64"
$stage = "dist\$name"
if (Test-Path dist) { Remove-Item -LiteralPath dist -Recurse -Force }
New-Item -ItemType Directory -Force "$stage\docs\images" | Out-Null
Copy-Item $exe, README.md, CHANGELOG.md, LICENSE, THIRD_PARTY_LICENSES.txt $stage
Copy-Item docs\images\hero.webp, docs\images\demo.webp "$stage\docs\images"
Compress-Archive -Path $stage -DestinationPath "dist\$name.zip"
$hash = (Get-FileHash "dist\$name.zip" -Algorithm SHA256).Hash.ToLower()
"$hash  $name.zip" | Set-Content "dist\$name.zip.sha256"
# インストーラー（NSIS があるときだけ。GitHub Actions では必須）
$makensis = (Get-Command makensis -ErrorAction SilentlyContinue).Source
if (-not $makensis) { $makensis = "${env:ProgramFiles(x86)}\NSIS\makensis.exe" }
if (Test-Path $makensis) {
    $setup = "$name-setup.exe"
    Invoke-Checked { & $makensis -V2 -INPUTCHARSET UTF8 "-DVERSION=$version" "-DSTAGE=$root\$stage" "-DOUT=$root\dist\$setup" installer\mimir-wand.nsi }
    "$((Get-FileHash "dist\$setup" -Algorithm SHA256).Hash.ToLower())  $setup" | Set-Content "dist\$setup.sha256"
    "作りました: dist\$setup"
} elseif ($env:CI) {
    throw 'NSIS がないので、インストーラーを作れません'
} else {
    "NSIS がないので、インストーラーは作りません"
}

# アプリ内の更新に使う署名と latest.json。秘密鍵はリポジトリの外に置く。
# TAURI_CLI には tauri.js の場所を指定する（npm の @tauri-apps/cli）
$key = if ($env:MIMIR_WAND_SIGNING_KEY) { $env:MIMIR_WAND_SIGNING_KEY } else { Join-Path $env:USERPROFILE '.mimir-wand\update.key' }
# GitHub Actions では、秘密鍵を環境変数 TAURI_SIGNING_PRIVATE_KEY で渡す
$fromEnv = [bool]$env:TAURI_SIGNING_PRIVATE_KEY
if ((Get-Content assets\update.pub -Raw) -and ($fromEnv -or (Test-Path $key))) {
    if (-not $env:TAURI_CLI) { throw 'TAURI_CLI が指定されていません' }
    if ($fromEnv) {
        Invoke-Checked { node $env:TAURI_CLI signer sign "dist\$name.zip" }
    } else {
        # パスワードは、ここで tauri が尋ねる
        Invoke-Checked { node $env:TAURI_CLI signer sign -f $key "dist\$name.zip" }
    }
    $signature = (Get-Content "dist\$name.zip.sig" -Raw).Trim()
    $url = "https://github.com/equinox79/Mimir-wand/releases/download/v$version/$name.zip"
    @{ version = $version; platforms = @{ 'windows-x86_64' = @{ url = $url; signature = $signature } } } | ConvertTo-Json -Depth 4 | Set-Content dist\latest.json
    "署名しました: dist\latest.json（zip と一緒にリリースに載せる）"
} elseif ($env:CI) {
    throw '署名できません（Secrets の TAURI_SIGNING_PRIVATE_KEY を確かめてください）'
} else {
    "署名していません（公開鍵か秘密鍵がないので、この版はアプリ内の更新に出ません）"
}
"作りました: dist\$name.zip"
"SHA-256: $hash"
