#requires -Version 5.1
# All operations run on synthetic keys. The script under test is dot-sourced
# to avoid opening any Registry hive or notifying Explorer.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\tools\windows-shell.ps1')

class MemoryKey {
    [hashtable] $Values = @{}
    [hashtable] $Children = @{}
    [string[]] GetSubKeyNames() { return @($this.Children.Keys) }
    [string[]] GetValueNames() { return @($this.Values.Keys) }
    [object] GetValue([string]$name, $default, $mode) { return $this.Values[$name] }
    [string] GetValueKind([string]$name) { return 'String' }
    [void] SetValue([string]$name, [string]$value, $kind) { $this.Values[$name] = $value }
    [void] DeleteValue([string]$name, [bool]$strict) { $this.Values.Remove($name) }
    [object] OpenSubKey([string]$path, [bool]$write) {
        $node = $this
        foreach ($part in $path.Split('\')) {
            $node = $node.Children[$part]
            if (!$node) { return $null }
        }
        return $node
    }
    [object] CreateSubKey([string]$path) {
        $node = $this
        foreach ($part in $path.Split('\')) {
            if (!$node.Children[$part]) { $node.Children[$part] = [MemoryKey]::new() }
            $node = $node.Children[$part]
        }
        return $node
    }
    [void] DeleteSubKey([string]$path, [bool]$strict) {
        $node = $this
        $parts = $path.Split('\')
        for ($i = 0; $i -lt $parts.Length - 1; $i++) { $node = $node.Children[$parts[$i]] }
        $leaf = $node.Children[$parts[-1]]
        if ($leaf.Children.Count -or $leaf.Values.Count) { throw 'Unexpected non-empty deletion' }
        $node.Children.Remove($parts[-1])
    }
    [void] Dispose() {}
}

function Assert-Equal($actual, $expected) {
    if ($actual -cne $expected) { throw "Expected [$expected], got [$actual]" }
}
function Assert-Refused([scriptblock]$operation) {
    try { & $operation } catch { return }
    throw 'Expected refusal'
}

$exe = 'C:\テスト 用\[x] & (A)\nisaba.exe'
$plan = Get-NisabaShellPlan $exe
$menu = 'AllFilesystemObjects\shell\Nisaba.Dev.Open'
$prog = 'Nisaba.Dev.Text'
$cu = [MemoryKey]::new()
$lm = [MemoryKey]::new()
$txt = $cu.CreateSubKey('.txt')
$txt.Values[''] = 'Other.Text'
$others = $cu.CreateSubKey('.txt\OpenWithProgids')
$others.Values['Other.Text'] = ''
$otherMenu = $cu.CreateSubKey('AllFilesystemObjects\shell\Other.Open')
$otherMenu.Values[''] = 'Other'
Assert-Equal (Invoke-NisabaShellChange $cu $lm $plan Status) NotInstalled
Assert-Equal $cu.Children.Count 2
Assert-Refused { Invoke-NisabaShellChange $cu $lm $plan Update }
Assert-Refused { Get-NisabaShellPlan 'C:\%1\nisaba.exe' }
Assert-Refused { Get-NisabaShellPlan 'C:\bad" app.exe' }
foreach ($actionName in 'Install','Install','Update','Status') {
    Assert-Equal (Invoke-NisabaShellChange $cu $lm $plan $actionName) Installed
}
foreach ($verb in $menu,"$prog\shell\open") {
    Assert-Equal $cu.OpenSubKey($verb,$false).Values['MultiSelectModel'] Document
    Assert-Equal $cu.OpenSubKey("$verb\command",$false).Values[''] ('"' + $exe + '" "%1"')
}
Assert-Equal $cu.OpenSubKey($menu,$false).Values[''] 'nisaba で開く'
Assert-Equal $txt.Values[''] 'Other.Text'
foreach ($ext in 'txt','log','md','markdown','csv','tsv','json','jsonc','jsonl','ndjson') {
    Assert-Equal $cu.OpenSubKey(".$ext\OpenWithProgids",$false).Values.ContainsKey($prog) $true
}
$others.Values.Remove($prog)
Assert-Equal (Invoke-NisabaShellChange $cu $lm $plan Status) Incomplete
Assert-Equal (Invoke-NisabaShellChange $cu $lm $plan Update) Installed
$different = Get-NisabaShellPlan 'D:\another\nisaba.exe'
foreach ($op in 'Install','Update','Uninstall') {
    Assert-Refused { Invoke-NisabaShellChange $cu $lm $different $op }
}
$cmd = $cu.OpenSubKey("$menu\command",$false)
$cmd.Values[''] = 'other command'
Assert-Refused { Invoke-NisabaShellChange $cu $lm $plan Uninstall }
Assert-Equal $others.Values.ContainsKey($prog) $true
Assert-Equal $cmd.Values[''] 'other command'
$cmd.Values[''] = $plan["$menu\command"]['']
foreach ($op in 'Uninstall','Uninstall','Status') {
    Assert-Equal (Invoke-NisabaShellChange $cu $lm $plan $op) NotInstalled
}
Assert-Equal $cu.OpenSubKey($prog,$false) $null
Assert-Equal $cu.OpenSubKey($menu,$false) $null
Assert-Equal $others.Values.Count 1
Assert-Equal $others.Values['Other.Text'] ''
Assert-Equal $otherMenu.Values[''] 'Other'
Assert-Equal $txt.Values[''] 'Other.Text'
Assert-Equal $lm.Children.Count 0
$others.Values[$prog] = ''
Assert-Refused { Invoke-NisabaShellChange $cu $lm $plan Install }
Assert-Equal $cu.OpenSubKey($prog,$false) $null
$cu.CreateSubKey($menu).Values['NisabaExecutable'] = $exe
Assert-Refused { Invoke-NisabaShellChange $cu $lm $plan Uninstall }
Assert-Equal $others.Values.ContainsKey($prog) $true
$cu.OpenSubKey($menu,$false).Values.Clear()
$cu.DeleteSubKey($menu,$false)
$others.Values.Remove($prog)
$lm.CreateSubKey($menu).Values[''] = 'machine-wide'
Assert-Refused { Invoke-NisabaShellChange $cu $lm $plan Install }
Assert-Equal $lm.OpenSubKey($menu,$false).Values[''] 'machine-wide'
Assert-Equal $cu.OpenSubKey($prog,$false) $null
Write-Output 'Explorer menu and Open with registration tests passed using in-memory keys.'
