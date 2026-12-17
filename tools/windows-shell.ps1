#requires -Version 5.1
<#
.SYNOPSIS
Register nisaba in the current user's Explorer menu and Open with list.
.EXAMPLE
.\tools\windows-shell.ps1 Install -Executable '.\builds\nisaba-windows-arm64-dev.exe'
.EXAMPLE
.\tools\windows-shell.ps1 Status -Executable '.\builds\nisaba-windows-arm64-dev.exe'
.EXAMPLE
.\tools\windows-shell.ps1 Update -Executable '.\builds\nisaba-windows-arm64-dev.exe'
.EXAMPLE
.\tools\windows-shell.ps1 Uninstall -Executable '.\builds\nisaba-windows-arm64-dev.exe'
.NOTES
Update repairs an installation at the same path. Uninstall the old path
before moving the executable. The old file may already have been removed.
#>
[CmdletBinding(SupportsShouldProcess)]
param(
    [Parameter(Position=0)]
    [ValidateSet('Install','Update','Status','Uninstall')]
    [string]$Action = 'Status',
    [Parameter(Position=1)]
    [string]$Executable
)

function Get-NisabaShellPlan([string]$Exe) {
    # Direct executable invocation. No cmd.exe, PowerShell or file contents.
    # A percent in the program path could be mistaken for a verb placeholder.
    if ($Exe -notmatch '\.exe$' -or $Exe -match '[%"\x00-\x1f]') {
        throw 'Supply an .exe path without percent signs, quotes or control characters.'
    }
    $command = '"{0}" "%1"' -f $Exe
    $prog = 'Nisaba.Dev.Text'
    $menu = 'AllFilesystemObjects\shell\Nisaba.Dev.Open'
    $plan = [ordered]@{
        $prog = [ordered]@{ NisabaExecutable = $Exe; '' = 'nisaba' }
        "$prog\shell" = @{}
        "$prog\shell\open" = @{ MultiSelectModel = 'Document' }
        "$prog\shell\open\command" = @{ '' = $command }
        $menu = [ordered]@{
            NisabaExecutable = $Exe
            '' = 'nisaba で開く'
            Icon = '"{0}",0' -f $Exe
            MultiSelectModel = 'Document'
        }
        "$menu\command" = @{ '' = $command }
    }
    foreach ($ext in 'txt','log','md','markdown','csv','tsv','json','jsonc','jsonl','ndjson') {
        $plan[".$ext\OpenWithProgids"] = @{ $prog = '' }
    }
    return $plan
}

function Get-NisabaShellState($User, $Machine, $Plan) {
    # Inspect every entry before changing any. Never shadow another copy
    # installed for all users. Shared keys can contain arbitrary other apps.
    $owned = $false
    $ownsProgId = $false
    $missing = $false
    foreach ($path in $Plan.Keys) {
        $values = $Plan[$path]
        $shared = $path.StartsWith('.')
        $root = $values.Contains('NisabaExecutable')
        $key = $Machine.OpenSubKey($path, $false)
        if ($null -ne $key) {
            try {
                if (!$shared -or $key.GetValueNames() -contains 'Nisaba.Dev.Text') {
                    return 'Conflict'
                }
            } finally { $key.Dispose() }
        }
        $key = $User.OpenSubKey($path, $false)
        if ($null -eq $key) {
            $missing = $true
            continue
        }
        try {
            $names = $key.GetValueNames()
            if ($root) {
                if ($names -notcontains 'NisabaExecutable') { return 'Conflict' }
                $owned = $true
                if ($path -eq 'Nisaba.Dev.Text') { $ownsProgId = $true }
            }
            if (!$shared) {
                foreach ($name in $names) {
                    if (!$values.Contains($name)) { return 'Conflict' }
                }
                foreach ($sub in $key.GetSubKeyNames()) {
                    if (!$Plan.Contains("$path\$sub")) { return 'Conflict' }
                }
            }
            foreach ($name in $values.Keys) {
                if ($names -notcontains $name) { $missing = $true; continue }
                if (($shared -and !$ownsProgId) -or $key.GetValueKind($name) -ne 'String' -or
                    ![string]::Equals($key.GetValue($name, $null, 'DoNotExpandEnvironmentNames'),
                                      $values[$name], [StringComparison]::Ordinal)) {
                    return 'Conflict'
                }
            }
        } finally { $key.Dispose() }
    }
    if (!$owned) { return 'NotInstalled' }
    if ($missing) { return 'Incomplete' }
    return 'Installed'
}

function Invoke-NisabaShellChange($User, $Machine, $Plan, [string]$Operation) {
    $state = Get-NisabaShellState $User $Machine $Plan
    if ($Operation -eq 'Status') { return $state }
    if ($state -eq 'Conflict') {
        throw 'Another installation or unknown registration exists. No entries were changed.'
    }
    if ($Operation -eq 'Uninstall') {
        if ($state -eq 'NotInstalled') { return $state }
        # Remove our alternate handler first. Leave shared keys themselves,
        # extension defaults, UserChoice and third-party handlers untouched.
        $paths = @($Plan.Keys)
        [array]::Reverse($paths)
        foreach ($path in $paths) {
            $key = $User.OpenSubKey($path, $true)
            if ($null -eq $key) { continue }
            try {
                $names = @($Plan[$path].Keys)
                [array]::Reverse($names) # delete ownership markers last
                foreach ($name in $names) {
                    $key.DeleteValue($name, $false)
                }
                $empty = !$key.GetValueNames().Length -and !$key.GetSubKeyNames().Length
            } finally { $key.Dispose() }
            if (!$path.StartsWith('.') -and $empty) { $User.DeleteSubKey($path, $false) }
        }
    } else {
        if ($Operation -eq 'Update' -and $state -eq 'NotInstalled') {
            throw 'Install nisaba first.'
        }
        foreach ($path in $Plan.Keys) {
            $key = $User.CreateSubKey($path)
            try {
                foreach ($name in $Plan[$path].Keys) {
                    $key.SetValue($name, $Plan[$path][$name], 'String')
                }
            } finally { $key.Dispose() }
        }
    }
    return Get-NisabaShellState $User $Machine $Plan
}

# Dot-sourcing loads only the functions for in-memory tests.
if ($MyInvocation.InvocationName -eq '.') { return }
$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($Executable)) { throw 'Specify -Executable <path to nisaba.exe>.' }
$exe = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Executable)
$plan = Get-NisabaShellPlan $exe
$present = [IO.File]::Exists($exe)
$write = $Action -ne 'Status'
if ($write) {
    if ($Action -ne 'Uninstall' -and !$present) { throw 'Cannot find the specified executable.' }
    if (!$PSCmdlet.ShouldProcess("Explorer settings for $exe", $Action)) { return }
    if (!('Nisaba.ShellEvents' -as [type])) {
        Add-Type -Namespace Nisaba -Name ShellEvents -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("shell32.dll")]
public static extern void SHChangeNotify(int eventId, uint flags, System.IntPtr a, System.IntPtr b);
'@
    }
}
$mutex = [Threading.Mutex]::new($false, 'Local\Nisaba.Dev.ShellRegistration')
try {
    try { $locked = $mutex.WaitOne(5000) }
    catch [Threading.AbandonedMutexException] { $locked = $true }
    if (!$locked) { throw 'Another nisaba registration is in progress.' }
    $machine = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('Software\Classes')
    $user = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Classes', $write)
    if ($null -eq $user -and $Action -eq 'Install') {
        $user = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Classes')
    }
    if ($null -eq $user) { throw 'The current user has no Software\Classes key.' }
    $result = Invoke-NisabaShellChange $user $machine $plan $Action
    if ($write) { [Nisaba.ShellEvents]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero) }
    [pscustomobject]@{ Registration = $result; Executable = $exe; FilePresent = $present }
} finally {
    if ($null -ne $user) { $user.Dispose() }
    if ($null -ne $machine) { $machine.Dispose() }
    if ($locked) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
}
