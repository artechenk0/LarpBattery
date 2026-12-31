param([Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'
function Invoke-ReleaseGit {
    $result = & git @args
    if ($LASTEXITCODE) { throw "Git failed: $args" }
    return $result
}
Push-Location $PSScriptRoot
try {
    if (Invoke-ReleaseGit status --porcelain) { throw 'Commit or stash local changes first.' }
    if ((Invoke-ReleaseGit branch --show-current) -ne 'main') { throw 'Run from main.' }
    $tag = "v$Version"
    if (Invoke-ReleaseGit tag --list $tag) { throw "Tag already exists: $tag" }
    $start = Invoke-ReleaseGit rev-parse HEAD
    node scripts/release/version.mjs --set $Version
    if ($LASTEXITCODE) { throw 'Version update failed' }
    & ./build.ps1 release
    if ((Invoke-ReleaseGit rev-parse HEAD) -ne $start -or (Invoke-ReleaseGit diff --cached --name-only)) {
        throw 'HEAD or index changed during the build. Review before committing.'
    }
    Invoke-ReleaseGit commit -m "Release $tag" -- Cargo.lock crates/batteryshow-windows/Cargo.toml crates/batteryshow-windows/tauri.conf.json frontend/package.json frontend/package-lock.json
    Invoke-ReleaseGit tag -a $tag -m "BatteryShow $tag"
    Write-Host "Local release ready. To publish: git push --atomic origin main refs/tags/$tag"
} finally { Pop-Location }
