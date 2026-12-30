# Read-only Windows Installer database inspection. Never open an installer session.
$env:PSModulePath = "$PSHOME\Modules"
$s = Get-AuthenticodeSignature -LiteralPath $file
if ($s.Status -ne 'Valid' -or !$s.SignerCertificate) { throw 'signature' }
$subject = $s.SignerCertificate.Subject
if ($kind -eq 'vigem') {
    if ($subject -notlike 'CN=Nefarius Software Solutions e.U., O=Nefarius Software Solutions e.U.,*') { throw 'signer' }
} elseif ($subject -ne 'CN=David Lane, O=David Lane, L=KISSIMMEE, S=Florida, C=US') { throw 'signer' }
if ($kind -eq 'host') {
    $engine = New-Object -ComObject WindowsInstaller.Installer
    $db = $engine.OpenDatabase($file,0)
    function Read-InstallerValue([string]$query) {
        $view = $db.OpenView($query)
        [void]$view.Execute()
        $record = $view.Fetch()
        if (!$record) { throw 'missing field' }
        $record.StringData(1)
        [void]$view.Close()
    }
    $props = @{'ProductVersion'=$expected; 'ProductName'='Sunshine'; 'Manufacturer'='LizardByte'; 'UpgradeCode'='{512A3D1B-BE16-401B-A0D1-59BBA3942FB8}'}
    foreach($key in $props.Keys) {
        if ((Read-InstallerValue "SELECT Value FROM Property WHERE Property='$key'") -ne $props[$key]) { throw 'package' }
    }
    foreach($feature in 'CM_C_firewall','CM_C_autostart','CM_C_application','CM_C_assets','RunSunshineInstallScripts') {
        if ((Read-InstallerValue "SELECT Feature FROM Feature WHERE Feature='$feature'") -ne $feature) { throw 'features' }
    }
    if ((Read-InstallerValue "SELECT Condition FROM InstallExecuteSequence WHERE Action='CA_SunshineInstallSilent'") -ne 'NOT Installed AND UILevel <= 3') { throw 'silent' }
    if ((Read-InstallerValue "SELECT Component_ FROM File WHERE File='CM_FP_firewall.scripts.add_firewall_rule.bat'") -ne 'CM_CP_firewall.scripts.add_firewall_rule.bat') { throw 'firewall component' }
    if ((Read-InstallerValue "SELECT Feature_ FROM FeatureComponents WHERE Component_='CM_CP_firewall.scripts.add_firewall_rule.bat'") -ne 'CM_C_firewall') { throw 'firewall feature' }
    if ((Read-InstallerValue "SELECT Target FROM CustomAction WHERE Action='CA_SunshineInstallSilent'") -notlike '*sunshine-setup.ps1* -Action install -Silent') {throw 'setup'}
}
'verified'
