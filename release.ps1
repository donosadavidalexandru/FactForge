# Publish a new FactForge version to GitHub Releases. Run from a normal PowerShell:
#   .\release.ps1 0.2.0 "What changed, one or two lines"
# It bumps the version, runs the tests and the render check, signs the exe with your
# minisign key (asks for its password), tags, pushes and creates the GitHub release.
# Installed copies of FactForge see the release on their next start.
param(
    [Parameter(Mandatory)][string]$Version,
    [string]$Notes = ""
)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$key = "$env:USERPROFILE\.minisign\factforge.key"

if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version must look like 1.2.3" }
if (-not (Test-Path $key)) { throw "Signing key not found at $key (see RELEASING.md)" }
if (git status --porcelain) { throw "Commit or stash your changes first." }
if ((git branch --show-current) -ne 'main') { throw "Release from the main branch." }
$current = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if ([version]$Version -le [version]$current) { throw "New version $Version must be higher than the current $current." }

function Invoke-Step($what, [scriptblock]$cmd) {
    Write-Host "`n== $what" -ForegroundColor Cyan
    & $cmd
    if ($LASTEXITCODE) { throw "$what failed" }
}

try {
    # The first `version = ` line in Cargo.toml is the [package] version. Written without a BOM.
    $toml = [IO.File]::ReadAllText("$PSScriptRoot\Cargo.toml")
    $toml = ([regex]'(?m)^version = ".+"').Replace($toml, "version = `"$Version`"", 1)
    [IO.File]::WriteAllText("$PSScriptRoot\Cargo.toml", $toml)

    Invoke-Step "Unit tests" { cargo test --release }
    Invoke-Step "Release build" { cargo build --release }
    Invoke-Step "Render check" { powershell -ExecutionPolicy Bypass -File "$PSScriptRoot\tests\render-check.ps1" }

    New-Item -ItemType Directory -Force dist | Out-Null
    Copy-Item target\release\factforge.exe dist\FactForge.exe -Force
    # The trusted comment must be exactly "factforge v<version>": the updater checks it.
    Invoke-Step "Sign (enter your minisign password)" { minisign -S -s $key -m dist\FactForge.exe -t "factforge v$Version" }
    Invoke-Step "Check signature against minisign.pub" { minisign -V -p minisign.pub -m dist\FactForge.exe }
} catch {
    git checkout -- Cargo.toml Cargo.lock
    throw
}

Invoke-Step "Commit and tag" { git commit -qam "Release v$Version"; if (-not $LASTEXITCODE) { git tag "v$Version" } }
Invoke-Step "Push" { git push origin main "v$Version" }
if (-not $Notes) { $Notes = "FactForge $Version" }
Invoke-Step "GitHub release" { gh release create "v$Version" dist\FactForge.exe dist\FactForge.exe.minisig --title "FactForge $Version" --notes $Notes }
Write-Host "`nReleased v$Version. Running copies will offer the update on their next start." -ForegroundColor Green
