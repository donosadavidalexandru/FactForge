# Render self-check: renders tests\test-plan.json with the free voice and pulls
# a few frames out as PNGs so they can be eyeballed or compared to a baseline.
# Usage: powershell -File tests\render-check.ps1 [-Exe path\to\FactForge.exe] [-Out test-out\name]
param(
    [string]$Exe = "$PSScriptRoot\..\target\release\factforge.exe",
    [string]$Out = "$PSScriptRoot\..\test-out\latest"
)
$ErrorActionPreference = 'Stop'
$history = "$env:APPDATA\FactForge\history.txt"
$hadHistory = Test-Path $history
if ($hadHistory) { Copy-Item $history "$history.bak" -Force }

if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
New-Item -ItemType Directory -Force $Out | Out-Null
try {
    # Pipe through Out-String so the GUI-subsystem exe's stdout is captured and we wait for it.
    & $Exe --render "$PSScriptRoot\test-plan.json" free $Out | Out-String | Write-Host
    $code = $LASTEXITCODE
} finally {
    # The pipeline appends each fact to history.txt, a test fact must not end up there.
    if ($hadHistory) { Move-Item "$history.bak" $history -Force } elseif (Test-Path $history) { Remove-Item $history }
}
if ($code -ne 0) { throw "render failed with exit code $code" }

$video = Get-ChildItem $Out -Recurse -Filter video.mp4 | Select-Object -First 1
if (-not $video) { throw "no video.mp4 produced" }
$ffmpeg = Get-ChildItem "$env:APPDATA\FactForge\tools\ffmpeg" -Recurse -Filter ffmpeg.exe | Select-Object -First 1
$ffprobe = Join-Path $ffmpeg.DirectoryName ffprobe.exe
if (Test-Path $ffprobe) { & $ffprobe -v error -show_entries stream=codec_name,width,height,duration -of compact $video.FullName }
foreach ($t in 1, 4, 8, 12, 16, 20) {
    & $ffmpeg.FullName -v error -y -ss $t -i $video.FullName -frames:v 1 -vf scale=360:-1 "$Out\frame_$t.png"
}
Write-Host "OK $($video.FullName)"
