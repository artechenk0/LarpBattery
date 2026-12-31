# Windows PowerShell 5.1 or PowerShell 7. Nothing here starts a device probe.
[CmdletBinding()]
param([ValidateSet('Both', 'Shell', 'Full')][string]$Build = 'Full')

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
    throw 'Build on Windows with the MSVC C++ build tools and Windows SDK.'
}
$root = Split-Path -Parent $PSScriptRoot
$previousTarget = $env:CARGO_TARGET_DIR
$previousRust = $env:RUSTUP_TOOLCHAIN

function Invoke-Checked {
    param([string]$Program, [string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Program $Arguments failed (exit $LASTEXITCODE)."
    }
}

function Build-Variant {
    param([string]$Name, [string[]]$Flags)
    Write-Host "Checking $Name..."
    Invoke-Checked cargo (@('clippy', '--workspace', '--all-targets', '--locked') + $Flags + @('--', '-D', 'warnings'))
    Invoke-Checked cargo (@('test', '--workspace', '--locked') + $Flags)
    Invoke-Checked cargo (@('build', '-p', 'batteryshow-windows', '--bin', 'BatteryShow', '--release', '--locked') + $Flags)
    $source = Join-Path $env:CARGO_TARGET_DIR 'release/BatteryShow.exe'
    $folder = if ($Name -eq 'full') {
        Join-Path $env:CARGO_TARGET_DIR 'portable'
    } else {
        Join-Path $env:CARGO_TARGET_DIR 'diagnostics/shell'
    }
    New-Item -ItemType Directory -Force -Path $folder | Out-Null
    $exe = Join-Path $folder 'BatteryShow.exe'
    Copy-Item -LiteralPath $source -Destination $exe -Force
    $hash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    "$($hash.ToLowerInvariant())  BatteryShow.exe" | Set-Content -LiteralPath "$exe.sha256" -Encoding Ascii
    Write-Host "Ready: $exe"
    Write-Host "SHA256: $hash"
}

Push-Location -LiteralPath $root
try {
    if (-not (Get-Command rustup -ErrorAction SilentlyContinue)) {
        throw 'Install Rust via rustup and reopen PowerShell. See docs/WINDOWS.md.'
    }
    $pin = Get-Content -LiteralPath 'rust-toolchain.toml' -Raw
    if ($pin -notmatch '(?m)^channel\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"') {
        throw 'Expected a pinned Rust version in rust-toolchain.toml.'
    }
    $toolchain = "$($Matches[1])-x86_64-pc-windows-msvc"
    $env:CARGO_TARGET_DIR = Join-Path $root 'target'
    $installed = & rustup toolchain list
    if ($LASTEXITCODE -ne 0) { throw 'Could not list Rust toolchains.' }
    if (-not ($installed -match "^$([regex]::Escape($toolchain))( |$)")) {
        Invoke-Checked rustup @('toolchain', 'install', $toolchain, '--profile', 'minimal', '--component', 'clippy,rustfmt')
    }
    $env:RUSTUP_TOOLCHAIN = $toolchain
    $components = & rustup component list --installed
    if ($LASTEXITCODE -ne 0) { throw 'Could not list installed components.' }
    foreach ($component in 'rustfmt', 'clippy') {
        if (-not ($components -match "^$component-")) {
            Invoke-Checked rustup @('component', 'add', $component)
        }
    }
    if ($Build -ne 'Shell') {
        if (-not (Test-Path -LiteralPath 'SOURCE_ID.txt' -PathType Leaf)) {
            if (-not (Get-Command npm.cmd -ErrorAction SilentlyContinue)) {
                throw 'Install Node.js with npm, or use the source archive with an embedded frontend.'
            }
            Push-Location -LiteralPath 'frontend'
            try {
                Invoke-Checked npm.cmd @('ci', '--no-fund')
                Invoke-Checked npm.cmd @('run', 'build')
            } finally { Pop-Location }
        }
        if (-not (Test-Path -LiteralPath 'frontend/dist/index.html' -PathType Leaf)) {
            throw 'The packaged frontend is missing. Extract the entire archive.'
        }
    }
    Invoke-Checked rustc @('-Vv')
    Invoke-Checked cargo @('fmt', '--all', '--', '--check')
    if (Test-Path -LiteralPath 'SOURCE_ID.txt') { Get-Content -LiteralPath 'SOURCE_ID.txt' }

    Invoke-Checked cargo @('build', '-p', 'batteryshow-windows', '--bin', 'battery-probe', '--locked', '--no-default-features')
    if (-not (Test-Path -LiteralPath 'target/debug/battery-probe.exe' -PathType Leaf)) {
        throw 'Expected target/debug/battery-probe.exe for G435-smart.cmd.'
    }
    if ($Build -ne 'Full') { Build-Variant -Name 'shell' -Flags @('--no-default-features') }
    if ($Build -ne 'Shell') { Build-Variant -Name 'full' -Flags @() }
} finally {
    $env:RUSTUP_TOOLCHAIN = $previousRust
    $env:CARGO_TARGET_DIR = $previousTarget
    Pop-Location
}
