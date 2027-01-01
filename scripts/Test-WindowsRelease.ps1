#Requires -Version 7.3
<#
.SYNOPSIS
Checks the installer, its embedded application, the QuietShift bridge and the portable EXE.
.DESCRIPTION
Run on a protected Windows host. No candidate is executed. Defender may quarantine
files. Only use release staging copies. A scan is evidence for this engine and
intelligence version at this time, not a guarantee of safety.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Directory,
    [ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version = (Get-Content -Raw "$PSScriptRoot/../package.json" | ConvertFrom-Json).version,
    [switch]$RequireSigned,
    [switch]$ProjectSigned,
    [switch]$WriteManifest,
    [string]$Receipt
)

$ErrorActionPreference = 'Stop'
$log = 'Microsoft-Windows-Windows Defender/Operational'

function Get-ActiveDefender {
    $status = Get-CimInstance -Namespace root/Microsoft/Windows/Defender -ClassName MSFT_MpComputerStatus
    if ($status.AMRunningMode -ne 'Normal' -or !$status.AMServiceEnabled -or !$status.AntivirusEnabled -or
        !$status.RealTimeProtectionEnabled -or $status.DefenderSignaturesOutOfDate -ne $false -or
        !$status.AntivirusSignatureVersion -or !$status.AntivirusSignatureLastUpdated -or
        $status.AntivirusSignatureLastUpdated -lt (Get-Date).AddHours(-48)) {
        throw 'Release scan unavailable. Check Defender protection and update security intelligence on this Windows host.'
    }
    return $status
}

function Assert-DefenderScan([int]$Code, [string]$Output, [string]$Path, [string]$ExpectedHash) {
    # MpCmdRun also returns zero after successful remediation. Fail closed on
    # unknown output, including unrecognized localizations of the clean message.
    if ($Code -ne 0 -or $Output -notmatch '(?im)^Scanning .+ found no threats\.\s*$' -or
        $Output -match '(?im)found [1-9][0-9]* threats?\b|^Cleaning started|^Threat\s*:') {
        throw "Defender did not confirm a clean scan of $Path (exit $Code). Review Protection history."
    }
    if (!(Test-Path -LiteralPath $Path -PathType Leaf) -or (Get-FileHash -LiteralPath $Path).Hash -ne $ExpectedHash) {
        throw "File missing or changed during the scan of $Path. Review Protection history."
    }
}

function Assert-NoDefenderEvents([long]$After, [string]$Folder) {
    $filter = "*[System[EventRecordID > $After and (EventID=1116 or EventID=1117 or EventID=1006 or EventID=1007 or EventID=1121)]]"
    try {
        $events = Get-WinEvent -LogName $log -FilterXPath $filter -ErrorAction Stop
    } catch {
        if ($_.FullyQualifiedErrorId -like 'NoMatchingEventsFound,*') { return }
        throw
    }
    # A per-run random folder also identifies events with a device path or a different drive alias.
    $marker = '\' + [IO.Path]::GetFileName($Folder) + '\'
    foreach ($event in $events) {
        $fields = ([xml]$event.ToXml()).Event.EventData.Data
        if (($fields.'#text' -join "`n").Contains($marker, [StringComparison]::OrdinalIgnoreCase)) {
            $name = ($fields | Where-Object Name -eq 'Threat Name').'#text'
            throw "Defender event $($event.Id) for the release scan ($name). Review Protection history."
        }
    }
}

function Assert-ReleaseManifest([string]$Path, [string[]]$Lines) {
    $expected = @(Get-Content -LiteralPath $Path)
    if ((($expected | Sort-Object) -join "`n") -cne (($Lines | Sort-Object) -join "`n")) {
        throw 'SHA256SUMS.txt does not match the two release files.'
    }
}

function Assert-WinDeckVersion($Info, [string]$Expected) {
    $numeric = "$($Info.FileMajorPart).$($Info.FileMinorPart).$($Info.FileBuildPart)"
    if ($Info.ProductName -cne 'WinDeck' -or $Info.ProductVersion -cne $Expected -or
        $numeric -cne $Expected -or $Info.FilePrivatePart -ne 0) {
        throw "Windows version metadata does not match WinDeck $Expected."
    }
}

function Assert-BridgeFiles([string]$Folder, [Collections.IDictionary]$Expected) {
    $files = @(Get-ChildItem -LiteralPath $Folder -Recurse -Force)
    $count = 0
    foreach ($item in $files) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Linked QuietShift file.' }
        if ($item.PSIsContainer) { continue }
        $name = [IO.Path]::GetRelativePath($Folder,$item.FullName).Replace('\','/')
        if (!$Expected.Contains($name) -or (Get-FileHash -LiteralPath $item.FullName).Hash -ne $Expected[$name]) {
            throw "Unexpected or changed QuietShift file $name."
        }
        $count++
    }
    if ($count -ne $Expected.Count) { throw 'Incomplete QuietShift installation.' }
}

function Test-WinDeckRelease {
    if ($ProjectSigned -and ($RequireSigned -or $Receipt)) {
        throw 'Project signing cannot issue a SignPath or CI receipt.'
    }
    if ($ProjectSigned) {
        $verifier = Join-Path $PSScriptRoot '../src-tauri/target/debug/examples/verify_publisher.exe'
        & cargo build --quiet --locked --manifest-path "$PSScriptRoot/../src-tauri/Cargo.toml" --example verify_publisher --target-dir "$PSScriptRoot/../src-tauri/target"
        if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $verifier -PathType Leaf)) {
            throw 'The pinned publisher verifier could not be built.'
        }
    }
    $root = (Get-Item -LiteralPath $Directory).FullName
    $setup = "WinDeck-$Version-x64-setup.exe"
    $portable = "WinDeck-$Version-x64-portable.exe"
    $manifest = Join-Path $root 'SHA256SUMS.txt'
    $mp = "$env:ProgramData\Microsoft\Windows Defender\Platform\CurrentVersion\MpCmdRun.exe"
    if (!(Test-Path -LiteralPath $mp)) { $mp = "$env:ProgramFiles\Windows Defender\MpCmdRun.exe" }
    $sevenZip = "$env:ProgramFiles\7-Zip\7z.exe"
    $status = Get-ActiveDefender
    Write-Host "Defender $($status.AMEngineVersion) / intelligence $($status.AntivirusSignatureVersion)"
    if (!(Get-WinEvent -ListLog $log).IsEnabled) { throw 'Defender event log is unavailable.' }
    $start = (Get-WinEvent -LogName $log -MaxEvents 1).RecordId
    $temp = [IO.Directory]::CreateTempSubdirectory('WinDeck-check-').FullName
    $hashes = [ordered]@{}
    try {
        foreach ($name in $setup, $portable) {
            $source = Join-Path $root $name
            $hashes[$name] = (Get-FileHash -LiteralPath $source).Hash.ToLowerInvariant()
            Copy-Item -LiteralPath $source -Destination $temp
        }
        $lines = @($hashes.Keys | ForEach-Object { "$($hashes[$_])  $_" })
        $hasManifest = Test-Path -LiteralPath $manifest
        if ($hasManifest) {
            Assert-ReleaseManifest $manifest $lines
        } elseif (($RequireSigned -or $ProjectSigned) -and !$WriteManifest) {
            throw 'Missing SHA256SUMS.txt for the signed release.'
        }
        $signer = $null
        foreach ($name in $setup, $portable, 'windeck.exe') {
            $path = Join-Path $temp $name
            if ($name -eq 'windeck.exe') {
                # Never start the installer to obtain the payload.
                & $sevenZip x -y "-o$temp" (Join-Path $temp $setup) windeck.exe 'qs-bridge\*' | Out-Host
                if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $path -PathType Leaf)) {
                    throw 'Unable to extract windeck.exe. Check the installer and Protection history.'
                }
                $hashes[$name] = (Get-FileHash -LiteralPath $path).Hash.ToLowerInvariant()
            }
            Assert-WinDeckVersion ([Diagnostics.FileVersionInfo]::GetVersionInfo($path)) $Version
            $signature = Get-AuthenticodeSignature -LiteralPath $path
            Write-Host "$name SHA256=$($hashes[$name]) Authenticode=$($signature.Status)"
            if ($ProjectSigned) {
                # A project certificate is private to WinDeck. Only the native verifier
                # with the checked-in certificate can decide this policy.
                & $verifier $path
                if ($LASTEXITCODE -ne 0) { throw "Invalid WinDeck project signature on $name." }
            } elseif ($signature.Status -eq 'NotSigned' -and !$RequireSigned) {
                Write-Warning "$name is unsigned."
            } elseif ($signature.Status -ne 'Valid') {
                throw "Invalid or missing Authenticode signature on $name."
            } elseif ($RequireSigned) {
                $thumbprint = $signature.SignerCertificate.Thumbprint
                if (!$thumbprint -or ($signer -and $signer -ne $thumbprint)) {
                    throw "Unexpected change of signing certificate on $name."
                }
                $signer = $thumbprint
            }
            $output = & $mp -Scan -ScanType 3 -File $path 2>&1 | Out-String
            $code = $LASTEXITCODE
            Write-Host $output.Trim()
            Assert-NoDefenderEvents $start $temp
            Assert-DefenderScan $code $output $path $hashes[$name]
        }
        $bridge = Join-Path $temp 'qs-bridge'
        $selected = Join-Path $temp 'bridge-hashes.json'
        $checkDir = if ($ProjectSigned -or $RequireSigned) { '-' } else { $bridge }
        & node "$PSScriptRoot/quietshift-bridge.cjs" audit $checkDir $selected (Join-Path $temp 'windeck.exe') (Join-Path $temp $portable)
        if ($LASTEXITCODE -ne 0) { throw 'QuietShift build differs from the verified tool selection.' }
        $expected = Get-Content -Raw -LiteralPath $selected | ConvertFrom-Json -AsHashtable
        if ($ProjectSigned -or $RequireSigned) {
            # The fixed lock covers the bootstrap. The signed seed binds all
            # variable files to the application hash and protected worker.
            $proof = Join-Path $temp 'components.json'
            & node "$PSScriptRoot/quietshift-components.cjs" audit $bridge $temp $proof
            if ($LASTEXITCODE -ne 0) { throw 'Invalid signed QuietShift component seed.' }
            $scan = Get-Content -Raw -LiteralPath $proof | ConvertFrom-Json -AsHashtable
            $expected = $scan.expected
            foreach ($name in $scan.worker,'qs-gate.exe') {
                $image = Join-Path $bridge $name
                if ($name -eq $scan.worker) {
                    Assert-WinDeckVersion ([Diagnostics.FileVersionInfo]::GetVersionInfo($image)) $scan.workerVersion
                }
                if ($ProjectSigned) {
                    & $verifier $image
                    if ($LASTEXITCODE -ne 0) { throw "Invalid project signature on $name." }
                } else {
                    $sig = Get-AuthenticodeSignature -LiteralPath $image
                    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Thumbprint -ne $signer) {
                        throw "Invalid signing identity on $name."
                    }
                }
                $output = & $mp -Scan -ScanType 3 -File $image 2>&1 | Out-String
                $code = $LASTEXITCODE
                Assert-NoDefenderEvents $start $temp
                Assert-DefenderScan $code $output $image $expected[$name]
                Write-Host "Verified and scanned $name SHA256=$($expected[$name])"
            }
        } else {
            # A separate Actions artifact, never sent to end users directly.
            $worker = Join-Path $temp 'worker.exe'
            Copy-Item -LiteralPath (Join-Path $root 'worker.exe') -Destination $worker
            Assert-WinDeckVersion ([Diagnostics.FileVersionInfo]::GetVersionInfo($worker)) $Version
            & node "$PSScriptRoot/quietshift-build.cjs" audit $worker
            if ($LASTEXITCODE -ne 0) { throw 'Wrong administration worker tool selection.' }
            $workerHash = (Get-FileHash -LiteralPath $worker).Hash
            if ((Get-AuthenticodeSignature -LiteralPath $worker).Status -ne 'NotSigned') { throw 'Unexpected worker signature.' }
            $output = & $mp -Scan -ScanType 3 -File $worker 2>&1 | Out-String
            $code = $LASTEXITCODE
            Assert-NoDefenderEvents $start $temp
            Assert-DefenderScan $code $output $worker $workerHash
            if ((Get-FileHash -LiteralPath (Join-Path $root 'worker.exe')).Hash -ne $workerHash) { throw 'Worker changed during scan.' }
            Write-Host "Scanned unsigned worker SHA256=$workerHash"
        }
        Assert-BridgeFiles $bridge $expected
        $node = Join-Path $bridge 'runtime/node.exe'
        $official = Get-AuthenticodeSignature -LiteralPath $node
        if ($official.Status -ne 'Valid' -or $official.SignerCertificate.Subject -notmatch '^CN=OpenJS Foundation,') {
            throw 'Incorrect OpenJS signature on the installed runtime.'
        }
        $output = & $mp -Scan -ScanType 3 -File $bridge 2>&1 | Out-String
        $code = $LASTEXITCODE
        Assert-NoDefenderEvents $start $temp
        Assert-DefenderScan $code $output $node $expected['runtime/node.exe']
        Assert-BridgeFiles $bridge $expected
        Write-Host "Verified and scanned $($expected.Count) QuietShift files including the signed Node.js runtime."
        $null = Get-ActiveDefender
        foreach ($name in $hashes.Keys) {
            if ((Get-FileHash -LiteralPath (Join-Path $temp $name)).Hash -ne $hashes[$name]) {
                throw "Scanned file changed after verification ($name)."
            }
            if ($name -ne 'windeck.exe' -and (Get-FileHash -LiteralPath (Join-Path $root $name)).Hash -ne $hashes[$name]) {
                throw "Release input changed during verification ($name)."
            }
        }
        Assert-NoDefenderEvents $start $temp
        if ($hasManifest) {
            Assert-ReleaseManifest $manifest $lines
        } elseif ($WriteManifest) {
            $stream = [IO.File]::Open($manifest, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
            try { $stream.Write([Text.Encoding]::UTF8.GetBytes(($lines -join "`n") + "`n")) }
            finally { $stream.Dispose() }
        }
        if ($Receipt) {
            if (!$RequireSigned -or !$hasManifest -or $env:POLICY -cne 'release-signing' -or
                $env:BUNDLE_ID -notmatch '^[1-9][0-9]+$' -or $env:GITHUB_EVENT_NAME -ne 'workflow_dispatch') {
                throw 'Only a verified production bundle can receive a receipt.'
            }
            $hashes['SHA256SUMS.txt'] = (Get-FileHash -LiteralPath $manifest).Hash.ToLowerInvariant()
            $hashes['admin/worker.exe'] = $expected[$scan.worker]
            $hashes['qs-gate.exe'] = $expected['qs-gate.exe']
            [ordered]@{
                repository = $env:GITHUB_REPOSITORY
                commit = $env:GITHUB_SHA
                run = $env:GITHUB_RUN_ID
                attempt = $env:GITHUB_RUN_ATTEMPT
                bundle = $env:BUNDLE_ID
                tag = "v$Version"
                policy = $env:POLICY
                signer = $signer
                intelligence = $status.AntivirusSignatureVersion
                hashes = $hashes
            } | ConvertTo-Json -Depth 3 | Set-Content -LiteralPath $Receipt -Encoding utf8NoBOM
        }
        Write-Host 'Verified both release packages and the embedded application.'
    } finally {
        Remove-Item -LiteralPath $temp -Recurse -Force
    }
}

# Dot-source only to exercise the checks with inert test data.
if ($MyInvocation.InvocationName -ne '.') { Test-WinDeckRelease }
