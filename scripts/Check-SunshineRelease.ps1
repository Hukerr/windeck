#Requires -Version 7.3
<#
.SYNOPSIS
Read-only review of an upstream Sunshine release on Windows. Never installs or publishes.
.DESCRIPTION
Pass -FixtureDirectory to verify a previously downloaded latest.json and the matching
unmodified installer. With no arguments this downloads both to a temporary directory.
Only a review record is printed. No credentials or write access to any repository required.
#>
[CmdletBinding()]
param([string]$FixtureDirectory)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$name = 'Sunshine-Windows-AMD64-installer.msi'
$temp = $null
try {
    if ($FixtureDirectory) {
        $folder = (Resolve-Path -LiteralPath $FixtureDirectory).Path
    } else {
        $temp = [IO.Directory]::CreateTempSubdirectory('WinDeck-review-')
        $folder = $temp.FullName
        Invoke-WebRequest -Uri 'https://api.github.com/repositories/438803890/releases/latest' -MaximumRedirection 0 -TimeoutSec 30 -OutFile (Join-Path $folder latest.json)
    }
    $release = [IO.File]::ReadAllText((Join-Path $folder latest.json)) | ConvertFrom-Json
    if ($release.draft -ne $false -or $release.prerelease -ne $false -or $release.tag_name -cnotmatch '^v[0-9]{1,9}\.[0-9]{1,9}\.[0-9]{1,9}$') { throw 'Expected a stable release' }
    $expected = $release.tag_name.Substring(1)
    if ([version]$expected -lt [version]'2026.914.233613') { throw 'Unsupported installer contract' }
    $asset = @($release.assets | Where-Object { $_.name -ceq $name })
    if ($asset.Count -ne 1) { throw 'Missing or ambiguous Windows installer' }
    $asset = $asset[0]
    $url = "https://github.com/SunshineStream/Sunshine/releases/download/$($release.tag_name)/$name"
    if ($asset.browser_download_url -cne $url -or $asset.state -ne 'uploaded' -or $asset.digest -notmatch '^sha256:[0-9a-f]{64}$' -or $asset.size -lt 1MB -or $asset.size -gt 200MB) { throw 'Invalid source, size or digest' }
    $file = Join-Path $folder $name
    if ($temp) {
        $handler = [Net.Http.HttpClientHandler]::new()
        $handler.AllowAutoRedirect = $false
        $client = [Net.Http.HttpClient]::new($handler)
        try {
            $client.DefaultRequestHeaders.UserAgent.ParseAdd('WinDeck-Release-Review/1.0')
            $uri = [Uri]$url
            for ($hop = 0; $hop -lt 5; $hop++) {
                $response = $client.GetAsync($uri, [Net.Http.HttpCompletionOption]::ResponseHeadersRead).GetAwaiter().GetResult()
                try {
                    if ($response.StatusCode -eq 200) {
                        if ($response.Content.Headers.ContentLength -ne $asset.size) { throw 'Unexpected download length' }
                        $stream = [IO.File]::Open($file, 'CreateNew', 'Write', 'None')
                        try { $response.Content.CopyToAsync($stream).GetAwaiter().GetResult() | Out-Null } finally { $stream.Dispose() }
                        break
                    }
                    if ([int]$response.StatusCode -notin 301,302,303,307,308) { throw 'Official download unavailable' }
                    $uri = $response.Headers.Location
                    if (!$uri.IsAbsoluteUri -or $uri.Scheme -ne 'https' -or !$uri.IsDefaultPort -or $uri.UserInfo -or $uri.Fragment -or
                        $uri.Host -notin 'release-assets.githubusercontent.com','objects.githubusercontent.com','github-releases.githubusercontent.com') { throw 'Unexpected redirect' }
                } finally { $response.Dispose() }
            }
        } finally { $client.Dispose() }
    }
    $digest = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
    if ((Get-Item -LiteralPath $file).Length -ne $asset.size -or "sha256:$digest" -ne $asset.digest) { throw 'Installer mismatch' }
    $kind = 'host'
    $verify = Join-Path $PSScriptRoot '../src-tauri/src/streaming/verify.ps1'
    # Windows Installer can retain a database handle until the COM apartment
    # closes. Match the desktop client's short-lived verification process.
    $result = & "$PSHOME/pwsh.exe" -NoProfile -NonInteractive -Command {
        param($file, $expected, $kind, $verify)
        $ErrorActionPreference = 'Stop'
        & ([scriptblock]::Create([IO.File]::ReadAllText($verify)))
    } -args $file, $expected, $kind, $verify
    if ($LASTEXITCODE -ne 0 -or $result -ne 'verified') { throw 'Failed publisher or installer inspection' }
    [ordered]@{
        upstream = $url
        tag = $release.tag_name
        bytes = $asset.size
        sha256 = $digest
        signature = 'Valid'
        source = "https://github.com/SunshineStream/Sunshine/tree/$($release.tag_name)"
        license = "https://github.com/SunshineStream/Sunshine/blob/$($release.tag_name)/LICENSE"
        disposition = 'review-only'
    } | ConvertTo-Json
} finally {
    if ($null -ne $temp -and $temp.Exists) { $temp.Delete($true) }
}
