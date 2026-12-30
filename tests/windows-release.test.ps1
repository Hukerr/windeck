#Requires -Version 7.3
# Unit tests use inert data and do not change Windows settings or require a scanner.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/../scripts/Test-WindowsRelease.ps1" -Directory $PSScriptRoot

function Assert-Rejected([string]$Reason, [scriptblock]$Action) {
    try { & $Action } catch {
        if ($_.Exception.Message -notlike "*$Reason*") { throw }
        return
    }
    throw "Expected rejection containing '$Reason'."
}

$work = [IO.Directory]::CreateTempSubdirectory('WinDeck-release-test-').FullName
try {
    & {
        $ProjectSigned = $true
        $RequireSigned = $true
        Assert-Rejected 'cannot issue' { Test-WinDeckRelease }
        $RequireSigned = $false
        $Receipt = 'ci.json'
        Assert-Rejected 'cannot issue' { Test-WinDeckRelease }
    }
    $metadata = [pscustomobject]@{
        ProductName='WinDeck'; ProductVersion='0.2.7'
        FileMajorPart=0; FileMinorPart=2; FileBuildPart=7; FilePrivatePart=0
    }
    Assert-WinDeckVersion $metadata '0.2.7'
    Assert-Rejected 'version metadata' { Assert-WinDeckVersion $metadata '0.2.6' }
    $metadata.FileBuildPart = 6
    Assert-Rejected 'version metadata' { Assert-WinDeckVersion $metadata '0.2.7' }
    $metadata.FileBuildPart = 7
    $metadata.ProductName = 'another product'
    Assert-Rejected 'version metadata' { Assert-WinDeckVersion $metadata '0.2.7' }

    $file = Join-Path $work 'sample.txt'
    [IO.File]::WriteAllText($file, 'inert data')
    $hash = (Get-FileHash -LiteralPath $file).Hash
    $ok = "Scan finished.`r`nScanning $file found no threats.`r`n"
    $expected = @{ 'sample.txt' = $hash }
    Assert-BridgeFiles $work $expected
    Assert-Rejected 'Incomplete QuietShift' { Assert-BridgeFiles $work @{ 'sample.txt' = $hash; 'extra' = $hash } }
    Assert-Rejected 'changed QuietShift' { Assert-BridgeFiles $work @{ 'sample.txt' = 'invalid' } }
    Assert-Rejected 'changed QuietShift' { Assert-BridgeFiles $work @{ 'other.txt' = $hash } }
    $remediated = "Scanning $file found 1 threats.`r`nCleaning started...`r`nCleaning finished."
    Assert-DefenderScan 0 $ok $file $hash
    Assert-Rejected 'did not confirm' { Assert-DefenderScan 0 $remediated $file $hash }
    Assert-Rejected 'did not confirm' { Assert-DefenderScan 0 ($ok + $remediated) $file $hash }
    Assert-Rejected 'did not confirm' { Assert-DefenderScan 0 '' $file $hash }
    Assert-Rejected 'did not confirm' { Assert-DefenderScan 2 $ok $file $hash }
    [IO.File]::WriteAllText($file, 'changed')
    Assert-Rejected 'missing or changed' { Assert-DefenderScan 0 $ok $file $hash }
    Remove-Item -LiteralPath $file
    Assert-Rejected 'missing or changed' { Assert-DefenderScan 0 $ok $file $hash }

    $lines = @("$hash  example-setup.exe", "$hash  example-portable.exe")
    [IO.File]::WriteAllLines($file, $lines)
    Assert-ReleaseManifest $file $lines
    Assert-ReleaseManifest $file @($lines[1], $lines[0])
    Assert-Rejected 'does not match' { Assert-ReleaseManifest $file @($lines[0]) }
    Assert-Rejected 'does not match' { Assert-ReleaseManifest $file @($lines[0], $lines[0]) }

    # Only the active scan's unique folder should match, even with a device path.
    & {
        function Get-WinEvent($LogName, $FilterXPath, $ErrorAction) {
            if (!$LogName -or $FilterXPath -notlike '*EventRecordID > 99 *') { throw 'Unexpected event query' }
            $item = [pscustomobject]@{ Id = 1117 }
            $item | Add-Member ScriptMethod ToXml {
                '<Event><EventData><Data Name="Path">file:_\Device\Volume\WinDeck-check-abc\windeck.exe</Data><Data Name="Threat Name">test detection</Data></EventData></Event>'
            }
            $item
        }
        Assert-NoDefenderEvents 99 'C:\Temp\WinDeck-check-other'
        Assert-Rejected 'test detection' { Assert-NoDefenderEvents 99 'C:\Temp\WinDeck-check-abc' }
    }
    & {
        function Get-WinEvent { throw 'Event query failed' }
        Assert-Rejected 'Event query failed' { Assert-NoDefenderEvents 99 $work }
    }
    & {
        function Get-CimInstance { [pscustomobject]@{ AMRunningMode = 'Passive' } }
        Assert-Rejected 'scan unavailable' { Get-ActiveDefender }
    }
    Write-Host 'Windows release safeguard tests passed.'
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force
}
