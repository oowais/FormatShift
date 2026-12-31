# FormatShift update-signing key generator (issue #12).
#
# Generates the Ed25519 key pair used to sign Windows update packages
# (sparkle:edSignature in the appcast). Uses the official winsparkle-tool
# from the pinned WinSparkle 0.9.4 release, SHA256-verified before use.
#
# The PRIVATE key never leaves this machine and must never be committed
# or pasted into chat. After running this script:
#   1. Store the private key file's CONTENTS as the UPDATE_SIGNING_KEY
#      GitHub Actions secret (repo Settings -> Secrets and variables ->
#      Actions). CI reads it to sign each release's Setup.exe.
#   2. Keep a backup of the private key file in your password manager.
#      Losing it means future updates cannot be signed for existing
#      installs; rotating keys requires shipping an app update signed
#      with the old key first.
#   3. Share only the PUBLIC key printed below — it is committed into
#      the app source and pinned there.
#
# Usage:
#   powershell -File packaging/generate-update-key.ps1 [-OutFile <path>] [-Force]

param(
    [string]$OutFile = "$env:USERPROFILE\FormatShift-update-key-private.txt",
    [switch]$Force
)

$ErrorActionPreference = 'Stop'

$zipSha = '6037df37fc263bd1650a1c4949681a9d40ffe991d01f35892a406cb5d103c976'
$zipUri = 'https://github.com/vslavik/winsparkle/releases/download/v0.9.4/WinSparkle-0.9.4.zip'
$work = Join-Path $env:TEMP 'formatshift-winsparkle-tool'
$zip = Join-Path $work 'WinSparkle-0.9.4.zip'
$tool = Join-Path $work 'WinSparkle-0.9.4\bin\winsparkle-tool.exe'

if (-not (Test-Path $tool)) {
    New-Item -ItemType Directory -Force $work | Out-Null
    if (Test-Path $zip) {
        $existing = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLower()
        if ($existing -ne $zipSha) { Remove-Item -Force $zip }
    }
    if (-not (Test-Path $zip)) {
        Write-Host "Downloading pinned WinSparkle 0.9.4 tools"
        Invoke-WebRequest -Uri $zipUri -OutFile $zip
    }
    $actual = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLower()
    if ($actual -ne $zipSha) { throw "SHA256 MISMATCH for WinSparkle tools: $actual" }
    Expand-Archive -Path $zip -DestinationPath $work -Force
}

if ((Test-Path $OutFile) -and -not $Force) {
    throw "Key file already exists: $OutFile`nUse -Force to overwrite (rotating keys breaks updates for existing installs)."
}

& $tool generate-key --file $OutFile
if ($LASTEXITCODE -ne 0) { throw "generate-key failed" }

$pubLine = & $tool public-key --private-key-file $OutFile | Out-String
$match = [regex]::Match($pubLine, 'Public key:\s*(\S+)')
if (-not $match.Success) { throw "Could not read public key from tool output: $pubLine" }
$pub = $match.Groups[1].Value

Write-Host ""
Write-Host "Private key saved to: $OutFile" -ForegroundColor Yellow
Write-Host "Do NOT commit or share this file. Back it up in your password manager." -ForegroundColor Yellow
Write-Host ""
Write-Host "Public key (safe to commit):" -ForegroundColor Green
Write-Host $pub -ForegroundColor Green
Write-Host ""
Write-Host "Next steps:"
Write-Host "  1. Add the private key file's CONTENTS as the UPDATE_SIGNING_KEY secret:"
Write-Host "     https://github.com/oowais/FormatShift/settings/secrets/actions"
Write-Host "  2. Send the public key above so it can be pinned in the app source."
