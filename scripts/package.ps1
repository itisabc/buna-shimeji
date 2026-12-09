#Requires -Version 5.1
<#
.SYNOPSIS
    Build and package buna-shimeji for Windows x64 or Arm64.

.DESCRIPTION
    Automates the manual steps documented in doc/releasing.md (§1 構成 / §3 パッケージ).
    リポジトリルートを $PSScriptRoot から解決するため、どのカレントディレクトリから
    実行しても動作する。書き込み・削除は -OutputDir（既定 target/package）配下のみ。
    zip に加えて SHA256 を <zip>.sha256.txt（標準チェックサム形式）として出力する。

.PARAMETER Version
    Cargo パッケージの想定バージョン（例: 0.1.4）。指定してもバージョンは上書きせず、一致しなければ失敗する。

.PARAMETER SkipBuild
    指定時は Cargo のターゲットディレクトリにあるビルド済み exe を使う。版リソースは必須。

.PARAMETER OutputDir
    出力先ディレクトリ。省略時は <repo>/target/package。相対指定はリポジトリルート基準。

.PARAMETER Architecture
    指定時は対応する MSVC ターゲットを使う。-SkipBuild で省略すると、ターゲットディレクトリ直下の release を使う。

.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File scripts/package.ps1 -Architecture x64
.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File scripts/package.ps1 -Architecture arm64 -SkipBuild -Version 0.1.4
#>
[CmdletBinding()]
param(
    [Parameter()]
    [string]$Version,

    [Parameter()]
    [switch]$SkipBuild,

    [Parameter()]
    [string]$OutputDir,

    [ValidateSet('x64', 'arm64')]
    [string]$Architecture
)

$ErrorActionPreference = 'Stop'

# エラー時は英語メッセージで明示的に非ゼロ終了する（Stop の例外に依存しない）
function Fail {
    param([Parameter(Mandatory = $true)][string]$Message)
    [Console]::Error.WriteLine("ERROR: $Message")
    exit 1
}

# --- パス解決（カレントディレクトリ非依存） ---------------------------------
$RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path

if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $RepoRoot 'target\package'
}
elseif (-not [System.IO.Path]::IsPathRooted($OutputDir)) {
    $OutputDir = Join-Path $RepoRoot $OutputDir
}
$OutputDir = [System.IO.Path]::GetFullPath($OutputDir)

# --- 事前チェック -----------------------------------------------------------
$CargoToml = Join-Path $RepoRoot 'Cargo.toml'
if (-not (Test-Path -LiteralPath $CargoToml -PathType Leaf)) {
    Fail "Cargo.toml not found: $CargoToml"
}

$Files = @(
    'README.md', 'LICENSE'
    'conf\actions.xml', 'conf\behaviors.xml', 'conf\Mascot.xsd', 'conf\TintPalette.xsd'
    'conf\lang\en.toml', 'conf\lang\ja.toml', 'conf\settings.default.toml'
    'img\Shimeji\banner.bmp', 'img\KuroShimeji\banner.bmp'
    'img\GamingShimeji\conf\tint.xml', 'img\PastelShimeji\conf\tint.xml'
    foreach ($set in 'Shimeji', 'KuroShimeji', 'GamingShimeji', 'PastelShimeji') {
        1..46 | ForEach-Object { "img\$set\shime$_.png" }
    }
)
foreach ($file in $Files) {
    if (-not (Test-Path -LiteralPath (Join-Path $RepoRoot $file) -PathType Leaf)) {
        Fail "Required package file not found: $file"
    }
}

# --- バージョン決定 ---------------------------------------------------------
$previousEncoding = [Console]::OutputEncoding
Push-Location -LiteralPath $RepoRoot
try {
    [Console]::OutputEncoding = [Text.Encoding]::UTF8
    $metadataJson = & cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) {
        Fail "cargo metadata failed with exit code $LASTEXITCODE"
    }
    $metadata = $metadataJson | ConvertFrom-Json
    $package = $metadata.packages | Where-Object { $_.manifest_path -eq $CargoToml }
    if (-not $package) {
        Fail "Cargo metadata does not contain the package for $CargoToml"
    }
    if ($PSBoundParameters.ContainsKey('Version') -and $Version -cne $package.version) {
        Fail "Expected version $Version but Cargo package version is $($package.version)"
    }
    $Version = $package.version
    Write-Host "Packaging buna-shimeji v$Version"

    # --- ビルド -------------------------------------------------------------
    $triple = if ($Architecture) {
        @{ x64 = 'x86_64-pc-windows-msvc'; arm64 = 'aarch64-pc-windows-msvc' }[$Architecture]
    }
    if ($SkipBuild) {
        $TargetDir = $metadata.target_directory
        if ($triple) {
            $TargetDir = Join-Path $TargetDir $triple
        }
        $ExePath = Join-Path $TargetDir 'release\shimeji.exe'
    }
    else {
        $BuildArgs = @('build', '--release', '--locked', '--bin', 'shimeji', '--message-format=json-render-diagnostics')
        if ($triple) {
            $BuildArgs += @('--target', $triple)
        }
        Write-Host "Building release binary (cargo $BuildArgs)..."
        $buildMessages = & cargo @BuildArgs
        if ($LASTEXITCODE -ne 0) {
            Fail "cargo build --release failed with exit code $LASTEXITCODE"
        }
        $ExePath = $buildMessages | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object {
            $_.reason -eq 'compiler-artifact' -and $_.package_id -ceq $package.id -and
            $_.target.name -eq 'shimeji' -and $_.target.kind -contains 'bin' -and $_.executable
        } | Select-Object -ExpandProperty executable
        if ($ExePath.Count -ne 1) {
            Fail 'Cargo did not report exactly one executable for the shimeji binary'
        }
    }
}
finally {
    [Console]::OutputEncoding = $previousEncoding
    Pop-Location
}

if (-not (Test-Path -LiteralPath $ExePath -PathType Leaf)) {
    Fail "Release binary not found: $ExePath (build it first or omit -SkipBuild)"
}

$reader = [IO.BinaryReader]::new([IO.File]::OpenRead($ExePath))
try {
    if ($reader.ReadUInt16() -ne 0x5a4d) { Fail "Not a Windows executable: $ExePath" }
    $reader.BaseStream.Position = 0x3c
    $reader.BaseStream.Position = $reader.ReadUInt32()
    if ($reader.ReadUInt32() -ne 0x4550) { Fail "Invalid PE signature: $ExePath" }
    $machine = $reader.ReadUInt16()
} finally {
    $reader.Dispose()
}
$actual = switch ($machine) {
    0x8664 { 'x64' }
    0xaa64 { 'arm64' }
    default { Fail ('Unsupported PE machine 0x{0:X4}: {1}' -f $machine, $ExePath) }
}
if ($Architecture -and $actual -ne $Architecture) {
    Fail "Expected $Architecture but found $actual in $ExePath"
}
$exeVersion = [Diagnostics.FileVersionInfo]::GetVersionInfo($ExePath).FileVersion
if (-not $exeVersion) {
    Fail "Release binary has no FileVersion resource: $ExePath"
}
if ($exeVersion -cne $Version) {
    Fail "Expected FileVersion $Version but found $exeVersion in $ExePath"
}

# --- ステージ準備 -----------------------------------------------------------
$suffix = @{ x64 = 'win64'; arm64 = 'win-arm64' }[$actual]
$StageName = "buna-shimeji-v$Version-$suffix"
$StageDir  = Join-Path $OutputDir $StageName
$ZipPath   = Join-Path $OutputDir "$StageName.zip"

if (-not (Test-Path -LiteralPath $OutputDir -PathType Container)) {
    New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
}

# ステージは毎回作り直す（-OutputDir 配下のみを対象にする）
if (Test-Path -LiteralPath $StageDir) {
    Remove-Item -LiteralPath $StageDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

# --- コピー -----------------------------------------------------------------
Write-Host "Staging files into $StageDir"
$sources = [ordered]@{ 'shimeji.exe' = $ExePath }
foreach ($file in $Files) {
    $relativeDestination = if ($file -eq 'conf\settings.default.toml') { 'conf\settings.toml' } else { $file }
    $sources[$relativeDestination] = Join-Path $RepoRoot $file
}
foreach ($relative in $sources.Keys) {
    $destination = Join-Path $StageDir $relative
    [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($destination)) | Out-Null
    [IO.File]::Copy($sources[$relative], $destination)
}

# --- zip 作成 ---------------------------------------------------------------
Write-Host "Compressing archive..."
Add-Type -AssemblyName System.IO.Compression.FileSystem
$tempZip = Join-Path $OutputDir ([guid]::NewGuid().ToString('N') + '.tmp')
try {
    $zip = [IO.Compression.ZipFile]::Open($tempZip, 'Create')
    try {
        foreach ($relative in $sources.Keys) {
            $name = "$StageName/" + $relative.Replace('\', '/')
            $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, (Join-Path $StageDir $relative), $name)
        }
    } finally { $zip.Dispose() }
    $zip = [IO.Compression.ZipFile]::OpenRead($tempZip)
    try {
        if ($zip.Entries.Count -ne $sources.Count) { throw 'Unexpected package entry count' }
        foreach ($relative in $sources.Keys) {
            $entry = $zip.GetEntry("$StageName/" + $relative.Replace('\', '/'))
            $stream = $entry.Open()
            try { $packed = (Get-FileHash -InputStream $stream).Hash } finally { $stream.Dispose() }
            if ($packed -ne (Get-FileHash -LiteralPath $sources[$relative]).Hash) { throw "Package content mismatch: $relative" }
        }
    } finally { $zip.Dispose() }
    [IO.File]::Copy($tempZip, $ZipPath, $true)
} finally { [IO.File]::Delete($tempZip) }

# --- 結果表示 ---------------------------------------------------------------
$zipInfo = Get-Item -LiteralPath $ZipPath
$zipHash = (Get-FileHash -LiteralPath $ZipPath -Algorithm SHA256).Hash

# SHA256 をテキストファイルにも出力する（Release への添付・検証用）。
# 形式は標準チェックサム形式: "<SHA256>  <zip ファイル名>"
$HashPath = "$ZipPath.sha256.txt"
"$zipHash  $($zipInfo.Name)" | Set-Content -LiteralPath $HashPath -Encoding ASCII

Write-Host ""
Write-Host "Package created successfully:"
Write-Host "  Path   : $($zipInfo.FullName)"
Write-Host "  Size   : $($zipInfo.Length) bytes"
Write-Host "  SHA256 : $zipHash"
Write-Host "  Hash   : $HashPath"

exit 0
