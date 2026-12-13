#Requires -Version 5.1
param(
    [Parameter(Mandatory)][string]$ExePath
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot/..").Path
$exe = (Resolve-Path -LiteralPath $ExePath).Path
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("shimeji-package-test-" + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $tmp
Add-Type -AssemblyName System.IO.Compression.FileSystem
$savedTarget = $env:CARGO_TARGET_DIR
try {
    $tree = Join-Path $tmp 'source'
    $inputs = Join-Path $tmp 'inputs.zip'
    git -C $root archive --format=zip "--output=$inputs" HEAD -- conf img README.md LICENSE
    if ($LASTEXITCODE) { throw 'Could not prepare tracked fixture assets' }
    [IO.Compression.ZipFile]::ExtractToDirectory($inputs, $tree)
    $null = New-Item -ItemType Directory "$tree/scripts", "$tree/src"
    Copy-Item "$root/Cargo.toml", "$root/Cargo.lock" -Destination $tree
    Set-Content -LiteralPath "$tree/src/main.rs" -Value 'fn main() {}'
    Copy-Item -LiteralPath "$PSScriptRoot/package.ps1" -Destination "$tree/scripts"
    Set-Content -LiteralPath "$tree/conf/settings.toml.bak" -Value 'not for distribution'
    Set-Content -LiteralPath "$tree/img/Shimeji/extra.png" -Value 'not for distribution'

    $env:CARGO_TARGET_DIR = Join-Path $tmp 'cargo-output'
    $bin = New-Item -ItemType Directory -Force "$env:CARGO_TARGET_DIR/release"
    $candidate = Join-Path $bin.FullName 'shimeji.exe'
    $dest = Join-Path $tmp 'dist[1]'
    $current = [Diagnostics.FileVersionInfo]::GetVersionInfo($exe).FileVersion
    $decoy = New-Item -ItemType Directory -Force "$tmp/dist1/buna-shimeji-v$current-win64"
    Set-Content -LiteralPath (Join-Path $decoy.FullName 'wrong-tree.txt') -Value 'not the staged directory'
    $argsForPackage = @('-NoProfile','-File',"$tree/scripts/package.ps1",'-SkipBuild','-OutputDir',$dest)
    $bytes = [IO.File]::ReadAllBytes($exe)
    $machine = [BitConverter]::ToInt32($bytes, 0x3c) + 4
    [BitConverter]::GetBytes([uint16]0x014c).CopyTo($bytes, $machine)
    [IO.File]::WriteAllBytes($candidate, $bytes)
    & powershell.exe @argsForPackage
    if ($LASTEXITCODE -eq 0 -or (Test-Path -LiteralPath $dest)) { throw 'Non-x64 executable was not rejected before staging' }
    Copy-Item -LiteralPath $exe -Destination $candidate -Force
    [IO.File]::SetAttributes($candidate, [IO.FileAttributes]::Hidden)
    & powershell.exe @argsForPackage -Version '0.0.0-wrong'
    if ($LASTEXITCODE -eq 0 -or (Test-Path -LiteralPath $dest)) { throw 'Wrong version was not rejected before staging' }
    & powershell.exe @argsForPackage
    if ($LASTEXITCODE) { throw 'Valid package from alternate target directory failed' }
    $zip = [IO.Compression.ZipFile]::OpenRead((Get-ChildItem -LiteralPath $dest -Filter '*.zip').FullName)
    try {
        if ($zip.Entries.Name -contains 'wrong-tree.txt') { throw 'Packaged a wildcard-matched directory' }
        if ($zip.Entries.Name -contains 'settings.toml.bak' -or $zip.Entries.Name -contains 'extra.png') {
            throw 'Local files leaked into ZIP'
        }
        $entry = $zip.Entries | Where-Object Name -eq 'shimeji.exe'
        if (!$entry) { throw 'Required executable with Hidden attribute was omitted' }
        $stream = $entry.Open()
        try {
            if ((Get-FileHash -InputStream $stream).Hash -ne (Get-FileHash -LiteralPath $exe).Hash) {
                throw 'Packaged executable differs from build output'
            }
        } finally { $stream.Dispose() }
    } finally { $zip.Dispose() }
    # The executable must also match Cargo when the caller supplies no -Version.
    $manifest = Join-Path $tree 'Cargo.toml'
    $lock = Join-Path $tree 'Cargo.lock'
    foreach ($path in $manifest, $lock) {
        $content = [IO.File]::ReadAllText($path)
        $pattern = '(?m)(^name = "shimeji"\r?\nversion = ")' + [regex]::Escape($current) + '"'
        $updated = [regex]::Replace($content, $pattern, '${1}0.0.0-test"')
        if ($updated -ceq $content) { throw "Version fixture not found: $path" }
        [IO.File]::WriteAllText($path, $updated)
    }
    & powershell.exe @argsForPackage
    if ($LASTEXITCODE -eq 0 -or (Get-ChildItem -LiteralPath $dest -Filter '*0.0.0-test*')) { throw 'Stale executable was packaged' }
    Write-Output 'PASS: non-x64, wrong version and stale exe rejected, alternate target directory packaged, private extras excluded'
} finally {
    $env:CARGO_TARGET_DIR = $savedTarget
    Remove-Item -LiteralPath $tmp -Recurse -Force
}
# The last child intentionally returned nonzero for the stale executable.
exit 0
