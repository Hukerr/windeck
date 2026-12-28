#Requires -Version 7.3
# The key stays in the maintainer's personal certificate store. Use a fresh
# Cargo output directory so Tauri never patches or signs the developer's EXE.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Stage)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = (Resolve-Path "$PSScriptRoot/..").Path
$stageDir = (Resolve-Path -LiteralPath $Stage).Path
$version = (Get-Content -Raw "$root/package.json" | ConvertFrom-Json).version
$pin = [Convert]::FromBase64String((Get-Content -Raw "$root/src-tauri/src/quietshift/publisher.b64"))
$public = [System.Security.Cryptography.X509Certificates.X509Certificate2]::new($pin)
$signer = Get-Item -LiteralPath "Cert:\CurrentUser\My\$($public.Thumbprint)"
if (!$signer.HasPrivateKey -or ![Linq.Enumerable]::SequenceEqual[byte]($signer.RawData,$pin) -or
    $signer.NotBefore -gt (Get-Date) -or $signer.NotAfter -le (Get-Date)) {
    throw 'The pinned WinDeck code-signing key is unavailable or expired.'
}
$tool = Get-ChildItem -Path "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" |
    Sort-Object -Property { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
if (!$tool) { throw 'Windows SDK x64 SignTool required.' }

$portable = "WinDeck-$version-x64-portable.exe"
$setup = "WinDeck-$version-x64-setup.exe"
$release = Join-Path $stageDir 'build/release'
$assets = Join-Path $stageDir 'assets'
New-Item -ItemType Directory -Path $assets,$release | Out-Null
Copy-Item -LiteralPath "$stageDir/ci/$portable" -Destination "$assets/$portable"
Copy-Item -LiteralPath "$stageDir/input/windeck.exe" -Destination "$release/windeck.exe"
foreach ($file in "$assets/$portable","$release/windeck.exe") {
    if ((Get-AuthenticodeSignature -LiteralPath $file).Status -ne 'NotSigned') {
        throw 'Refusing to replace an existing signature.'
    }
    & $tool.FullName sign /fd sha256 /sha1 $signer.Thumbprint /d WinDeck $file
}

$config = Join-Path $stageDir 'project-signing.json'
@{ bundle = @{ windows = @{ certificateThumbprint = $signer.Thumbprint; digestAlgorithm = 'sha256' } } } |
    ConvertTo-Json -Depth 4 | Set-Content -Encoding utf8NoBOM -LiteralPath $config
$previous = $env:CARGO_TARGET_DIR
Push-Location $root
try {
    $env:CARGO_TARGET_DIR = Join-Path $stageDir 'build'
    & node node_modules/@tauri-apps/cli/tauri.js bundle --bundles nsis --ci --no-binary-patching --config $config
    Copy-Item -LiteralPath "$release/bundle/nsis/WinDeck_${version}_x64-setup.exe" -Destination "$assets/$setup"
} finally {
    $env:CARGO_TARGET_DIR = $previous
    Pop-Location
}
