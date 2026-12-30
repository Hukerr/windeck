# Windows Firewall COM API. Do not change other rules, profiles, or router mappings.
function Get-StreamingRules {
    @(
        @{name='WinDeck.Sunshine.Home.TCP'; protocol=6; ports='47984,47989,48010'}
        @{name='WinDeck.Sunshine.Home.UDP'; protocol=17; ports='47998-48000'}
        @{name='WinDeck.Sunshine.Home.Discovery'; protocol=17; ports='5353'}
    )
}
function Get-StreamingPolicy([string]$exe) {
    try {
        $fw = New-Object -ComObject HNetCfg.FwPolicy2
        if (!$fw.FirewallEnabled(2) -or !$fw.FirewallEnabled(4)) { return 'disabled' }
        if ($fw.BlockAllInboundTraffic(2) -or $fw.LocalPolicyModifyState -ne 0) { return 'policy' }
        $expected = Get-StreamingRules
        $found = 0
        $external = $false
        foreach($rule in $fw.Rules) {
            if ($rule.Direction -ne 1 -or !$rule.Enabled -or $rule.ApplicationName -ine $exe) { continue }
            if ($rule.Action -eq 0 -and ($rule.Profiles -band 2)) { return 'blocked' }
            if ($rule.Action -ne 1) { continue }
            if (($rule.Profiles -band 4) -or $rule.RemoteAddresses -notmatch '^LocalSubnet(,LocalSubnet6?)?$') { return 'broad' }
            if ($rule.Profiles -band 2) {
                $external = $true
                foreach ($item in $expected) {
                    if ($rule.Name -eq $item.name -and $rule.Protocol -eq $item.protocol -and $rule.LocalPorts -eq $item.ports -and $rule.Profiles -eq 2 -and !$rule.EdgeTraversal) { $found++ }
                }
            }
        }
        if ($found -eq $expected.Count) {return 'home'}
        if ($external) {return 'custom'}
        return 'missing'
    } catch { return 'unknown' }
}
function Enable-StreamingHome([string]$exe) {
    $state = Get-StreamingPolicy $exe
    if ($state -eq 'home') { return }
    if ($state -notin 'missing','custom') { throw 'unavailable' }
    $fw = New-Object -ComObject HNetCfg.FwPolicy2
    $added = @()
    try {
        foreach($item in (Get-StreamingRules)) {
            $old = $null
            try { $old = $fw.Rules.Item($item.name) } catch {}
            if ($old) {
                if ($old.ApplicationName -ine $exe -or $old.Profiles -ne 2 -or $old.Protocol -ne $item.protocol -or
                    $old.LocalPorts -ne $item.ports -or !$old.Enabled -or $old.Action -ne 1 -or $old.Direction -ne 1 -or $old.EdgeTraversal -or $old.RemoteAddresses -ne 'LocalSubnet') { throw 'collision' }
                continue
            }
            $entry = New-Object -ComObject HNetCfg.FWRule
            $entry.Name = $item.name
            $entry.ApplicationName = $exe
            $entry.Protocol = $item.protocol
            $entry.LocalPorts = $item.ports
            $entry.Direction = 1
            $entry.Action = 1
            $entry.Profiles = 2
            $entry.RemoteAddresses = 'LocalSubnet'
            $entry.EdgeTraversal = $false
            $entry.Enabled = $true
            $fw.Rules.Add($entry)
            $added += $item.name
        }
        if ((Get-StreamingPolicy $exe) -ne 'home') { throw 'policy' }
    } catch {
        foreach($name in $added) { $fw.Rules.Remove($name) }
        throw
    }
}
