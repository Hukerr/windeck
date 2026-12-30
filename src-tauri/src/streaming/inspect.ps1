# Read only. No Win32_Product queries (they can trigger MSI repair).
$defaultRoot = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'Sunshine'
$serviceKey = 'HKLM:\SYSTEM\CurrentControlSet\Services\SunshineService'
$servicePath = [string](Get-ItemProperty -LiteralPath $serviceKey -Name ImagePath -ErrorAction SilentlyContinue).ImagePath
$registrations = @(
    foreach ($branch in @('HKLM:\SOFTWARE','HKLM:\SOFTWARE\WOW6432Node','HKCU:\SOFTWARE')) {
        Get-ItemProperty "$branch\Microsoft\Windows\CurrentVersion\Uninstall\*" -ErrorAction SilentlyContinue |
            Where-Object { $_.DisplayName -match '^(Sunshine|Apollo)(\s|$)' }
    }
)
$hosts = @($registrations | Where-Object { $_.DisplayName -match '^Sunshine(\s|$)' })
$apollo = (Test-Path 'HKLM:\SYSTEM\CurrentControlSet\Services\ApolloService') -or
    @($registrations | Where-Object { $_.DisplayName -match '^Apollo(\s|$)' }).Count -gt 0 -or
    (Test-Path -LiteralPath (Join-Path (Split-Path $defaultRoot) 'Apollo\apollo.exe')) -or
    [bool](Get-Process -Name apollo -ErrorAction SilentlyContinue)
$root = $defaultRoot
if ($servicePath -match '^\s*"?([a-z]:\\[^"]+)\\tools\\sunshinesvc\.exe"?\s*$') { $root = $Matches[1] }
elseif ($hosts.Count -gt 0 -and $hosts[0].InstallLocation -match '^[a-z]:\\') { $root = $hosts[0].InstallLocation.TrimEnd('\') }
$exe = Join-Path $root 'sunshine.exe'
$bin = Get-Item -LiteralPath $exe -ErrorAction SilentlyContinue
$processes = @(Get-Process -Name sunshine -ErrorAction SilentlyContinue)
$version = if ($bin) { $bin.VersionInfo.ProductVersion } elseif ($hosts.Count) { $hosts[0].DisplayVersion } else { '' }
$serviceOk = ($servicePath.Trim().Trim('"') -ieq (Join-Path $root 'tools\sunshinesvc.exe'))
$legacy = (Test-Path 'HKLM:\SYSTEM\CurrentControlSet\Services\SunshineSvc')
$registered = $hosts.Count -eq 1 -and $hosts[0].Publisher -eq 'LizardByte' -and
    $hosts[0].WindowsInstaller -eq 1 -and ([string]$hosts[0].InstallLocation).TrimEnd('\') -ieq $root
$installed = [bool]($bin -or $servicePath -or $legacy -or $hosts.Count -or $processes.Count)
$foreign = ($bin -and ($bin.VersionInfo.CompanyName -ne 'LizardByte' -or $bin.VersionInfo.FileDescription -ne 'Sunshine')) -or $legacy -or $hosts.Count -gt 1 -or ($servicePath -and !$serviceOk) -or
    (!$servicePath -and $processes.Count -gt 0) -or $processes.Count -gt 1
$steam = $false
foreach ($key in 'HKCU:\Software\Valve\Steam','HKLM:\SOFTWARE\WOW6432Node\Valve\Steam','HKLM:\SOFTWARE\Valve\Steam') {
    $steamData = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
    foreach ($dir in $steamData.SteamPath,$steamData.InstallPath) {
        if ($dir -match '^[a-z]:\\' -and (Test-Path -LiteralPath (Join-Path $dir 'Steam.exe'))) { $steam = $true }
    }
}
$gpus = @()
try { $gpus = @(Get-CimInstance Win32_VideoController -OperationTimeoutSec 4 | ForEach-Object { [string]$_.Name }) } catch {}
$screens = 0
try { Add-Type -AssemblyName System.Windows.Forms; $screens = [Windows.Forms.Screen]::AllScreens.Count } catch {}
$audio = $false
try {
    $audio = @(Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\*' -ErrorAction Stop | Where-Object {$_.DeviceState -eq 1}).Count -gt 0 -and (Get-Service Audiosrv).Status -eq 'Running'
} catch {}
$addresses = @()
$private = $false
$connected = $false
try {
    $networks = @(Get-NetConnectionProfile)
    $connected = @($networks | Where-Object { $_.IPv4Connectivity -in 'LocalNetwork','Internet','Subnet' }).Count -gt 0
    $private = @($networks | Where-Object { $_.NetworkCategory -eq 'Private' -and $_.IPv4Connectivity -in 'LocalNetwork','Internet','Subnet' }).Count -gt 0
} catch {}
if ($private) {
    try {
        $trusted = @($networks | Where-Object { $_.NetworkCategory -eq 'Private' } | ForEach-Object { $_.InterfaceIndex })
        $addresses = @(Get-NetIPAddress -AddressFamily IPv4 | Where-Object {
            $_.InterfaceIndex -in $trusted -and $_.AddressState -eq 'Preferred' -and
            $_.IPAddress -match '^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)'
        } | Select-Object -ExpandProperty IPAddress -Unique | Select-Object -First 8)
    } catch {}
}
$vigem = Test-Path -LiteralPath ([IO.Path]::Combine([Environment]::SystemDirectory,'drivers','ViGEmBus.sys'))
$hid = (Test-Path 'HKLM:\SYSTEM\CurrentControlSet\Enum\ROOT\LIBVIRTUALHID')
$conflicts = @()
$portsKnown = $false
try {
    $tcp = @(Get-NetTCPConnection -State Listen -ErrorAction Stop)
    $udp = @(Get-NetUDPEndpoint -ErrorAction Stop)
    $conflicts = @(
        foreach ($item in $tcp) {
            if ($item.LocalPort -in 47984,47989,47990,48010 -and $item.OwningProcess -notin $processes.Id) { [int]$item.LocalPort }
        }
        foreach ($item in $udp) {
            if ($item.LocalPort -in 47998,47999,48000 -and $item.OwningProcess -notin $processes.Id) { [int]$item.LocalPort }
        }
    )
    $portsKnown = $true
} catch {}
[ordered]@{
    root=$root; standard=($root -ieq $defaultRoot); version=[string]$version; installed=$installed; executable=[bool]$bin
    apollo=$apollo; foreign=$foreign; registered=$registered; serviceOk=$serviceOk
    steam=$steam; computer=[Environment]::MachineName; gpus=$gpus; screens=$screens; audio=$audio
    connected=$connected; privateLan=$private; addresses=$addresses; firewall=(Get-StreamingPolicy $exe)
    vigem=$vigem; hid=$hid; ports=@($conflicts|Sort-Object -Unique); portsKnown=$portsKnown
    supported=([Environment]::Is64BitOperatingSystem -and [Environment]::OSVersion.Version.Build -ge 22000 -and $env:PROCESSOR_ARCHITECTURE -eq 'AMD64' -and !$env:PROCESSOR_ARCHITEW6432)
} | ConvertTo-Json -Depth 4 -Compress
