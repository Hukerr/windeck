#Requires -Version 7.3
# Only the official Windows x64 executable and its complete license are shipped.
param([Parameter(Mandatory)][string]$Destination)
$ErrorActionPreference = 'Stop'
$archive = $env:WINDECK_NODE_ZIP
$source = 'node-v24.24.0-win-x64'
if (!$archive) {
    $archive = Join-Path (Split-Path -Parent $Destination) '../node.zip'
    Invoke-WebRequest "https://nodejs.org/dist/v24.24.0/$source.zip" -OutFile $archive -MaximumRedirection 0 -TimeoutSec 120
}
if ((Get-FileHash -LiteralPath $archive).Hash -ne '97cde0e6f2bfc44422cdb37ea507ca06f257b8bd70852ee532d44684e46561fc') {
    throw 'Unexpected Node.js archive. Use the official 24.24.0 Windows x64 ZIP.'
}
New-Item -ItemType Directory -Path $Destination | Out-Null
$zip = [IO.Compression.ZipFile]::OpenRead($archive)
try {
    foreach ($name in 'node.exe', 'LICENSE') {
        $entry = $zip.GetEntry("$source/$name")
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $Destination $name))
    }
} finally { $zip.Dispose() }
$signature = Get-AuthenticodeSignature -LiteralPath (Join-Path $Destination 'node.exe')
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '^CN=OpenJS Foundation,') {
    throw 'The Node.js Windows signature could not be verified.'
}
