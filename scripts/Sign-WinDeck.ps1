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
New-Item -ItemType Directory -Path "$release/admin" | Out-Null
$worker = (Get-Content -Raw "$root/quietshift.components.json" | ConvertFrom-Json).components |
    Where-Object { $_.id -eq 'worker' }
$reuse = $worker.version -notin @('release', "v$version")
$workerSource = if ($reuse) { "$stageDir/approved-worker.exe" } else { "$stageDir/ci/worker.exe" }
Copy-Item -LiteralPath $workerSource -Destination "$release/admin/worker.exe"
function Sign-WinDeckImage([string]$file) {
    if ((Get-AuthenticodeSignature -LiteralPath $file).Status -ne 'NotSigned') {
        throw 'Refusing to replace an existing signature.'
    }
    & $tool.FullName sign /fd sha256 /sha1 $signer.Thumbprint /d WinDeck $file
}

$newImages = @("$release/windeck.exe", "$assets/$portable")
if (!$reuse) { $newImages += "$release/admin/worker.exe" }
& node "$PSScriptRoot/quietshift-build.cjs" audit @newImages
if ($LASTEXITCODE -ne 0) { throw 'Compilation and signing inputs disagree.' }
if ($reuse) {
    & node "$PSScriptRoot/quietshift-components.cjs" check-worker $stageDir
    & cargo build --quiet --locked --manifest-path "$root/src-tauri/Cargo.toml" --example verify_publisher --target-dir "$root/src-tauri/target"
    & "$root/src-tauri/target/debug/examples/verify_publisher.exe" "$release/admin/worker.exe"
    if ($LASTEXITCODE -ne 0) { throw 'Invalid publisher on the previous worker.' }
} else {
    Sign-WinDeckImage "$release/admin/worker.exe"
}
Sign-WinDeckImage "$assets/$portable"
Sign-WinDeckImage "$release/windeck.exe"
& node "$PSScriptRoot/quietshift-components.cjs" seed $stageDir
Sign-WinDeckImage "$stageDir/components/qs-gate.exe"
& node "$PSScriptRoot/quietshift-components.cjs" seal $stageDir

$config = Join-Path $stageDir 'project-signing.json'
@{ bundle = @{ windows = @{ certificateThumbprint = $signer.Thumbprint; digestAlgorithm = 'sha256' } } } |
    ConvertTo-Json -Depth 4 | Set-Content -Encoding utf8NoBOM -LiteralPath $config
$previous = $env:CARGO_TARGET_DIR
if ($env:WINDECK_SIGNED_SEED) { throw 'Use a fresh signing process.' }
Push-Location $root
try {
    $env:CARGO_TARGET_DIR = Join-Path $stageDir 'build'
    $env:WINDECK_SIGNED_SEED = $stageDir
    & node node_modules/@tauri-apps/cli/tauri.js bundle --bundles nsis --ci --no-binary-patching --config $config
    Copy-Item -LiteralPath "$release/bundle/nsis/WinDeck_${version}_x64-setup.exe" -Destination "$assets/$setup"
} finally {
    $env:CARGO_TARGET_DIR = $previous
    $env:WINDECK_SIGNED_SEED = $null
    Pop-Location
    & node "$PSScriptRoot/quietshift-bridge.cjs"
}
