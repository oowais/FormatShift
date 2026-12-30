# FormatShift binary fetch script (PowerShell, Windows).
#
# Downloads the pinned FFmpeg/ffprobe full build into ./binaries and
# verifies its SHA256 before use. Requires 7-Zip (7z.exe) on PATH for
# extraction — NanaZip and the GitHub Actions windows runners provide it.
#
# Downloaded archives are KEPT in ./binaries and re-verified on every run:
# if a file is present and matches its pinned SHA256, the download is
# skipped. Re-runs (local dev, CI cache restores) are instant while staying
# fail-closed — a corrupt or stale file is re-downloaded, and a mismatch
# after download aborts.
#
# Usage:
#   powershell -File binaries/fetch_binaries.ps1

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

# Retry wrapper: download hosts (e.g. gyan.dev) occasionally answer 503
# under load; the POSIX script gets this from curl --retry, the ps1 needs
# it explicitly or CI flakes on transient upstream errors.
function Invoke-DownloadWithRetry {
    param([string]$Uri, [string]$OutFile, [int]$Attempts = 4)
    for ($i = 1; $i -le $Attempts; $i++) {
        try {
            Invoke-WebRequest -Uri $Uri -OutFile $OutFile
            return
        } catch {
            if ($i -eq $Attempts) { throw }
            Write-Host "Download failed (attempt $i/$Attempts), retrying: $($_.Exception.Message)"
            Start-Sleep -Seconds (5 * $i)
        }
    }
}

function Get-PinnedFile {
    param([string]$Uri, [string]$OutFile, [string]$ExpectedSha)
    # Reuses a previously downloaded file when it verifies against the
    # pinned hash; otherwise downloads and verifies. Fails closed.
    if (Test-Path $OutFile) {
        $existing = (Get-FileHash -Algorithm SHA256 $OutFile).Hash.ToLower()
        if ($existing -eq $ExpectedSha) {
            Write-Host "Using cached $OutFile (SHA256 verified)"
            return
        }
        Write-Host "Cached $OutFile failed verification, re-downloading"
        Remove-Item -Force $OutFile
    }
    Write-Host "Downloading $OutFile"
    Invoke-DownloadWithRetry -Uri $Uri -OutFile $OutFile
    $actual = (Get-FileHash -Algorithm SHA256 $OutFile).Hash.ToLower()
    if ($actual -ne $ExpectedSha) {
        Write-Error "SHA256 MISMATCH for $OutFile`n  expected: $ExpectedSha`n  actual:   $actual"
        exit 1
    }
}

$Base = 'https://www.gyan.dev/ffmpeg/builds/packages'
$Pkg = 'ffmpeg-2026-12-24-git-2e805fa820-full_build.7z'
$ExpectedSha = '1b191c8007a0e7613867774d8a245f74daca0fbf2e5450f7a7af464e06adcf08'

Write-Host "FFmpeg (Windows, pinned $Pkg)"
Get-PinnedFile -Uri "$Base/$Pkg" -OutFile $Pkg -ExpectedSha $ExpectedSha

Write-Host 'Extracting'
& 7z x -y "-oextract" $Pkg | Out-Null
if ($LASTEXITCODE -ne 0) { Write-Error '7z extraction failed'; exit 1 }

Get-ChildItem -Path 'extract' -Filter 'ffmpeg.exe' -Recurse |
    Select-Object -First 1 | Copy-Item -Destination './ffmpeg.exe'
Get-ChildItem -Path 'extract' -Filter 'ffprobe.exe' -Recurse |
    Select-Object -First 1 | Copy-Item -Destination './ffprobe.exe'

Remove-Item -Recurse -Force 'extract'
if (-not (Test-Path './ffmpeg.exe') -or -not (Test-Path './ffprobe.exe')) {
    Write-Error "ffmpeg/ffprobe missing after extracting $Pkg"; exit 1
}

# --- AI upscaler: realesrgan-ncnn-vulkan (pinned v0.2.0) ---
$EsrganBase = 'https://github.com/xinntao/Real-ESRGAN-ncnn-vulkan/releases/download/v0.2.0'
$EsrganPkg = 'realesrgan-ncnn-vulkan-v0.2.0-windows.zip'
$EsrganSha = '1bbbdb12d470af80b035c773682e144c6c2f6ece9210832a289af0a48ce3fa9a'

Write-Host "realesrgan-ncnn-vulkan (pinned v0.2.0)"
Get-PinnedFile -Uri "$EsrganBase/$EsrganPkg" -OutFile $EsrganPkg -ExpectedSha $EsrganSha
& 7z x -y "-oesrgan-extract" $EsrganPkg | Out-Null
if ($LASTEXITCODE -ne 0) { Write-Error '7z extraction failed'; exit 1 }
Get-ChildItem -Path 'esrgan-extract' -Filter 'realesrgan-ncnn-vulkan*' -Recurse -File |
    Copy-Item -Destination '.'
Get-ChildItem -Path 'esrgan-extract' -Filter 'vcomp*.dll' -Recurse -File |
    Copy-Item -Destination '.'
Remove-Item -Recurse -Force 'esrgan-extract'
if (-not (Test-Path './realesrgan-ncnn-vulkan.exe')) {
    Write-Error 'realesrgan-ncnn-vulkan.exe missing after extraction'; exit 1
}

# --- AI model weights (platform-independent) ---
# Provenance: mirrors of the canonical Real-ESRGAN ncnn weights; two
# independent mirrors agreed byte-for-byte at pin time (see THIRD-PARTY.md).
$ModelsBase = 'https://huggingface.co/edgetools/realesrgan/resolve/main'
New-Item -ItemType Directory -Force -Path 'models' | Out-Null
Write-Host 'AI model weights (pinned)'
Get-PinnedFile -Uri "$ModelsBase/realesrgan-x4plus.param" -OutFile "models/realesrgan-x4plus.param" -ExpectedSha '35330ececcea33b6c397a72548e788d5d53becee4734c50b7fada36e89f10a86'
Get-PinnedFile -Uri "$ModelsBase/realesrgan-x4plus.bin" -OutFile "models/realesrgan-x4plus.bin" -ExpectedSha '713ee713b0353afaa27976f0563a64a5043bd70b9bd8936c2e26e25ebcdbcddf'

Write-Host "Done. FFmpeg binaries are in $(Get-Location)"
