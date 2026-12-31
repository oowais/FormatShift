# FormatShift appcast generator (issue #12).
#
# Builds the Sparkle/WinSparkle appcast.xml for one Windows release —
# the feed the app's updater polls at
# releases/latest/download/appcast.xml. The enclosure signature is
# produced by `winsparkle-tool sign` in the release workflow; this
# script only assembles the XML (pure ASCII, no BOM).
#
# Usage (from the release workflow):
#   & packaging\new-appcast.ps1 -Version 0.1.3 `
#       -SetupPath packaging\out\FormatShift-0.1.3-Setup.exe `
#       -Signature <base64> -OutFile packaging\out\appcast.xml

param(
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$SetupPath,
    [Parameter(Mandatory = $true)][string]$Signature,
    [Parameter(Mandatory = $true)][string]$OutFile
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path $SetupPath)) { throw "Installer not found: $SetupPath" }
if ($Signature -notmatch '^[A-Za-z0-9+/]+={0,2}$') { throw "Signature is not base64" }

# Resolve PS paths to absolute filesystem paths for [System.IO.File].
$OutFile = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutFile)
$SetupPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($SetupPath)

$length = (Get-Item $SetupPath).Length
$url = "https://github.com/oowais/FormatShift/releases/download/v$Version/FormatShift-$Version-Setup.exe"
$notes = "https://github.com/oowais/FormatShift/releases/tag/v$Version"
$pubDate = (Get-Date).ToUniversalTime().ToString('R')

$lines = @(
    '<?xml version="1.0" encoding="UTF-8"?>'
    '<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">'
    '  <channel>'
    '    <title>FormatShift appcast</title>'
    '    <description>FormatShift Windows updates</description>'
    '    <language>en</language>'
    '    <item>'
    "      <title>FormatShift $Version</title>"
    "      <sparkle:version>$Version</sparkle:version>"
    "      <sparkle:releaseNotesLink>$notes</sparkle:releaseNotesLink>"
    "      <pubDate>$pubDate</pubDate>"
    "      <enclosure url=""$url"" length=""$length"" type=""application/octet-stream"" sparkle:os=""windows-x64"" sparkle:installerArguments=""/SILENT /SP- /NOICONS"" sparkle:edSignature=""$Signature"" />"
    '    </item>'
    '  </channel>'
    '</rss>'
)

# ASCII encoding: the content is pure ASCII and no BOM is written.
[System.IO.File]::WriteAllLines($OutFile, $lines, (New-Object System.Text.ASCIIEncoding))
Write-Host "appcast.xml written for v$Version ($length bytes)"
