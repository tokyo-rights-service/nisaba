#requires -Version 5.1
# Run only in a fresh, disposable Windows profile with the matching CPU.
# .\tests\windows-associations.ps1 -Installer .\nisaba-...-setup.exe -DisposableUser
# This exercises the real per-user installer. Never set extension defaults or UserChoice.
param([Parameter(Mandatory)][string]$Installer, [switch]$DisposableUser)
$ErrorActionPreference = 'Stop'
if (!$DisposableUser -or ![Environment]::Is64BitProcess) {
    throw 'Use 64-bit PowerShell in a disposable Windows account and specify -DisposableUser.'
}
$setup = (Get-Item -LiteralPath $Installer).FullName
if (![IO.File]::Exists($setup) -or $setup -notlike '*.exe') { throw 'Expected the setup executable.' }
$root = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\nisaba'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'nisaba.lnk'
$uninstall = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\nisaba'
$classes = 'Software\Classes'
$prog = 'Nisaba.Text'
$apps = 'Software\RegisteredApplications'
$cap = 'Software\nisaba\Capabilities'
$exts = '.txt','.log','.md','.markdown','.csv','.tsv','.json','.jsonc','.jsonl','.ndjson'
$cu = [Microsoft.Win32.Registry]::CurrentUser

function Read-Value($path, $name) {
    $key = $cu.OpenSubKey($path)
    if ($null -eq $key) { return $null }
    try { return $key.GetValue($name, $null, 'DoNotExpandEnvironmentNames') }
    finally { $key.Dispose() }
}
function Assert-String($path, $name, $expected) {
    $key = $cu.OpenSubKey($path)
    try {
        if (!$key -or $key.GetValueKind($name) -ne 'String' -or
            $key.GetValue($name) -cne $expected) {
            throw "Unexpected or missing registration at $path [$name]"
        }
    } finally { if ($key) { $key.Dispose() } }
}
function Assert-Absent {
    if ((Test-Path -LiteralPath $root) -or (Test-Path -LiteralPath $shortcut)) {
        throw 'Installation folder or shortcut already exists.'
    }
    foreach ($path in $uninstall, "$classes\$prog", $cap) {
        if (Test-Path -LiteralPath "HKCU:\$path") { throw "Unexpected key at $path" }
    }
    # Check names too. A REG_NONE handler can have no readable data.
    foreach ($path in @($apps) + @($exts | ForEach-Object { "$classes\$_\OpenWithProgids" })) {
        $key = $cu.OpenSubKey($path)
        if (!$key) { continue }
        try {
            $name = if ($path -eq $apps) { 'nisaba' } else { $prog }
            if ($key.GetValueNames() -contains $name) { throw "Existing registration at $path [$name]" }
        } finally { $key.Dispose() }
    }
}
function Invoke-Setup($file, [bool]$expectSuccess) {
    $process = Start-Process -FilePath $file -ArgumentList '/S' -Wait -PassThru
    if (($process.ExitCode -eq 0) -ne $expectSuccess) {
        throw "Unexpected exit code $($process.ExitCode) from $file"
    }
}
function Get-Defaults {
    foreach ($ext in $exts) {
        $choice = "Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$ext\UserChoice"
        [pscustomobject]@{
            Extension = $ext
            Default = Read-Value "$classes\$ext" ''
            ProgId = Read-Value $choice ProgId
            Hash = Read-Value $choice Hash
        }
    }
}
function Assert-Preserved {
    if ((Get-Defaults | ConvertTo-Json -Compress) -cne $defaults) {
        throw 'Extension defaults or UserChoice changed.'
    }
    Assert-String $handlers $other ''
}

Assert-Absent
$defaults = Get-Defaults | ConvertTo-Json -Compress
$handlers = "$classes\.txt\OpenWithProgids"
$other = 'Test.' + [guid]::NewGuid().ToString('N')
$conflict = "Software\$other\Capabilities"
$shared = $cu.CreateSubKey($handlers)
$registered = $cu.CreateSubKey($apps)
try {
    $shared.SetValue($other, '', 'String')
    $registered.SetValue('nisaba', $conflict, 'String')
    Invoke-Setup $setup $false
    Assert-String $apps nisaba $conflict
    Assert-Preserved
    $registered.DeleteValue('nisaba')
    Assert-Absent

    foreach ($phase in 'Install','Update') {
        Invoke-Setup $setup $true
        if (![IO.File]::Exists("$root\nisaba.exe")) { throw 'Missing nisaba.exe' }
        Assert-String $apps nisaba $cap
        Assert-String $cap ApplicationName nisaba
        if (!(Read-Value $cap ApplicationDescription)) { throw 'Missing application description.' }
        Assert-String "$classes\$prog\shell\open" MultiSelectModel Document
        Assert-String "$classes\$prog\shell\open\command" '' ('"{0}\nisaba.exe" "%1"' -f $root)
        foreach ($ext in $exts) {
            Assert-String "$classes\$ext\OpenWithProgids" $prog ''
            Assert-String "$cap\FileAssociations" $ext $prog
        }
        Assert-Preserved
        if ($phase -eq 'Install') {
            # The next install must repair a missing candidate.
            $shared.DeleteValue($prog)
        }
    }
    # A changed registration is no longer ours to replace or remove.
    $registered.SetValue('nisaba', $conflict, 'String')
    Invoke-Setup $setup $false
    Assert-String $apps nisaba $conflict
    Invoke-Setup "$root\Uninstall.exe" $true
    Assert-String $apps nisaba $conflict
    $registered.DeleteValue('nisaba')
    Assert-Preserved
    Assert-Absent
    # A clean reinstallation must also remove its own RegisteredApplications value.
    Invoke-Setup $setup $true
    Assert-String $apps nisaba $cap
    Invoke-Setup "$root\Uninstall.exe" $true
    Assert-Preserved
    Assert-Absent
    Write-Output 'Conflict, installation, update, removal and default preservation passed.'
} finally {
    # Leave any failed installation for inspection. Remove only synthetic values.
    if ($registered.GetValue('nisaba') -ceq $conflict) { $registered.DeleteValue('nisaba') }
    $shared.DeleteValue($other, $false)
    $registered.Dispose()
    $shared.Dispose()
}
