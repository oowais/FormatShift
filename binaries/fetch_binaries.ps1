# FormatShift binary fetch script (PowerShell, Windows).
#
# Downloads the pinned FFmpeg/ffprobe full build into ./binaries and
# verifies its SHA256 before use. Requires 7-Zip (7z.exe) on PATH for
# extraction — NanaZip and the GitHub Actions windows runners provide it.
#
# Usage:
#   powershell -File binaries/fetch_binaries.ps1

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

$Base = 'https://www.gyan.dev/ffmpeg/builds/packages'
$Pkg = 'ffmpeg-2026-12-24-git-2e805fa820-full_build.7z'
$ExpectedSha = '1b191c8007a0e7613867774d8a245f74daca0fbf2e5450f7a7af464e06adcf08'

Write-Host "Downloading FFmpeg (Windows, pinned $Pkg)"
Invoke-WebRequest -Uri "$Base/$Pkg" -OutFile $Pkg

Write-Host 'Verifying SHA256'
$ActualSha = (Get-FileHash -Algorithm SHA256 $Pkg).Hash.ToLower()
if ($ActualSha -ne $ExpectedSha) {
    Write-Error "SHA256 MISMATCH for $Pkg`n  expected: $ExpectedSha`n  actual:   $ActualSha"
    exit 1
}

Write-Host 'Extracting'
& 7z x -y "-oextract" $Pkg | Out-Null
if ($LASTEXITCODE -ne 0) { Write-Error '7z extraction failed'; exit 1 }

Get-ChildItem -Path 'extract' -Filter 'ffmpeg.exe' -Recurse |
    Select-Object -First 1 | Copy-Item -Destination './ffmpeg.exe'
Get-ChildItem -Path 'extract' -Filter 'ffprobe.exe' -Recurse |
    Select-Object -First 1 | Copy-Item -Destination './ffprobe.exe'

Remove-Item -Recurse -Force 'extract', $Pkg
Write-Host "Done. FFmpeg binaries are in $(Get-Location)"
