# Run the shipped firewall policy against in-memory objects only.
# Never create a live Windows Firewall COM object, even on a failed test.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
function Assert-Condition($Condition, [string]$Message) {
    if (!$Condition) { throw $Message }
}
function New-TestFirewall {
    $fw = [pscustomobject]@{ Rules = [System.Collections.ArrayList]::new(); On = $true; Block = $false; LocalPolicyModifyState = 0 }
    Add-Member -InputObject $fw -MemberType ScriptMethod -Name FirewallEnabled -Value { param($number) $this.On }
    Add-Member -InputObject $fw -MemberType ScriptMethod -Name BlockAllInboundTraffic -Value { param($number) $this.Block }
    return $fw
}
function New-TestRule {
    return [pscustomobject]@{ Name = ''; ApplicationName = ''; Protocol = 0; LocalPorts = ''; Direction = 0; Action = 0; Profiles = 0; RemoteAddresses = ''; EdgeTraversal = $false; Enabled = $false }
}
$scriptPath = Join-Path $PSScriptRoot '../src-tauri/src/streaming/firewall.ps1'
$source = [IO.File]::ReadAllText((Resolve-Path $scriptPath).Path)
$source = $source.Replace('New-Object -ComObject HNetCfg.FwPolicy2', '$script:mockPolicy')
$source = $source.Replace('New-Object -ComObject HNetCfg.FWRule', 'New-TestRule')
# ArrayList has different Item, Add and Remove semantics than the COM collection.
$source = $source.Replace('$fw.Rules.Item($item.name)', '($fw.Rules | Where-Object Name -eq $item.name)')
$source = $source.Replace('$fw.Rules.Add($entry)', '[void]$fw.Rules.Add($entry)')
$source = $source.Replace('$fw.Rules.Remove($name)', '$fw.Rules.Remove(($fw.Rules | Where-Object Name -eq $name))')
if ($source -match '(?i)ComObject|HNetCfg|New-NetFirewall|Set-NetFirewall|netsh') { throw 'Unexpected external firewall dependency' }
. ([scriptblock]::Create($source))
$script:mockPolicy = New-TestFirewall
$exe = 'C:\fixture\sunshine.exe'
Assert-Condition ((Get-StreamingPolicy $exe) -eq 'missing') 'fresh'
Enable-StreamingHome $exe
Enable-StreamingHome $exe
Assert-Condition ((Get-StreamingPolicy $exe) -eq 'home') 'managed'
Assert-Condition ($mockPolicy.Rules.Count -eq 3) 'no duplicates'
foreach ($rule in $mockPolicy.Rules) {
    Assert-Condition ($rule.ApplicationName -eq $exe -and $rule.Profiles -eq 2 -and $rule.RemoteAddresses -eq 'LocalSubnet') 'scope'
    Assert-Condition ($rule.Direction -eq 1 -and !$rule.EdgeTraversal -and $rule.LocalPorts -notmatch '47990') 'no console'
}
Assert-Condition ($mockPolicy.Rules[0].LocalPorts -eq '47984,47989,48010') 'game TCP'
Assert-Condition ($mockPolicy.Rules[1].LocalPorts -eq '47998-48000') 'game UDP'
Assert-Condition ($mockPolicy.Rules[2].LocalPorts -eq '5353') 'mDNS'
$mockPolicy.Rules[0].Profiles = 6
Assert-Condition ((Get-StreamingPolicy $exe) -eq 'broad') 'public'
$mockPolicy.Rules[0].Action = 0
Assert-Condition ((Get-StreamingPolicy $exe) -eq 'blocked') 'block'
$mockPolicy.On = $false
Assert-Condition ((Get-StreamingPolicy $exe) -eq 'disabled') 'off'
$mockPolicy.On = $true
$mockPolicy.Block = $true
Assert-Condition ((Get-StreamingPolicy $exe) -eq 'policy') 'managed policy'
$script:mockPolicy = New-TestFirewall
$other = New-TestRule
$other.Name = 'WinDeck.Sunshine.Home.Discovery'
$other.ApplicationName = 'C:\fixture\other.exe'
[void]$mockPolicy.Rules.Add($other)
$failed = $false
try { Enable-StreamingHome $exe } catch { $failed = $true }
Assert-Condition ($failed -and $mockPolicy.Rules.Count -eq 1 -and $mockPolicy.Rules[0] -eq $other) 'abort and undo only our additions'
Write-Output 'OK. Isolated firewall rule checks completed.'
