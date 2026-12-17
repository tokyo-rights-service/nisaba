#requires -Version 5.1
# Launch like Explorer, without changing associations or touching its menus.
$ErrorActionPreference = "Stop"
$project = Split-Path -Parent $PSScriptRoot
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$utf8 = [Text.UTF8Encoding]::new($false)
foreach ($cpu in 'arm64','x64') {
    $dir = Join-Path $env:TEMP ("nisaba-open-" + [guid]::NewGuid())
    $state = Join-Path $dir 'state'
    $folder = '原稿 & 確認'
    $names = @('文書 100% #1.txt','-開く.txt','x & y.md','data.csv')
    [IO.Directory]::CreateDirectory("$dir\$folder") | Out-Null
    [IO.File]::WriteAllText("$dir\$folder\nested.txt", 'nested', $utf8)
    foreach ($name in $names) {
        [IO.File]::WriteAllText("$dir\$name", 'original', $utf8)
    }
    $info = [Diagnostics.ProcessStartInfo]::new("$project\builds\nisaba-windows-$cpu-dev.exe")
    $info.UseShellExecute = $false
    $info.WorkingDirectory = $dir
    $info.EnvironmentVariables["NISABA_STATE_DIR"] = $state
    $info.EnvironmentVariables["NISABA_SEERE_DIR"] = $state
    $info.EnvironmentVariables["NISABA_RECOVERY"] = '1'
    $started = @()
    try {
        # Several independent one-item shell commands can race at cold start.
        foreach ($name in $names) {
            $info.Arguments = '"{0}\{1}"' -f $dir,$name
            $started += [Diagnostics.Process]::Start($info)
        }
        for ($i=0; $i -lt 100; $i++) {
            Start-Sleep -Milliseconds 150
            $alive = @($started | Where-Object { !$_.HasExited })
            if ($alive.Count -eq 1) {
                $main = $alive[0]
                $main.Refresh()
                if ($main.MainWindowHandle -ne [IntPtr]::Zero) {break}
            }
        }
        if ($i -eq 100 -or @($started | Where-Object { $_.HasExited -and $_.ExitCode -ne 0 }).Count) {
            throw "Expected one owner after cold start"
        }
        $info.Arguments = '"" "missing.txt" "{0}" "{1}"' -f $folder,$names[0]
        $send = [Diagnostics.Process]::Start($info)
        $started += $send
        if (!$send.WaitForExit(7000) -or $send.ExitCode -ne 0) {throw 'Handoff failed'}
        Start-Sleep -Milliseconds 2200
        $win = [Windows.Automation.AutomationElement]::FromHandle($main.MainWindowHandle)
        if ($win.Current.ProcessId -ne $main.Id) {throw 'Unexpected window'}
        $win.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close()
        if (!$main.WaitForExit(6500) -or $main.ExitCode -ne 0) {throw 'Close failed'}
        $lines = [IO.File]::ReadAllLines("$state\recovery\session.v1")
        $head = ConvertFrom-Json -InputObject $lines[0].Substring(65)
        $roots = $head.layout.workspace.tree.roots
        if (!$head.clean_exit -or $head.count -ne 5 -or $roots.Count -ne 1) {throw 'Incorrect session'}
        $root = [string]::new([char[]]$roots[0][0].Windows)
        if ([IO.Path]::GetFileName($root) -ne $folder) {throw 'Incorrect folder'}
        $opened = foreach ($line in $lines[1..($lines.Length-1)]) {
            $tab = (ConvertFrom-Json -InputObject $line.Substring(65))[1]
            if ($tab.document.origin) {
                [IO.Path]::GetFileName([string]::new([char[]]$tab.document.origin.path.Windows))
            }
        }
        if (Compare-Object $names $opened) {throw 'Files were lost or duplicated'}
        foreach ($name in $names) {
            if ([IO.File]::ReadAllText("$dir\$name") -ne 'original') {throw 'Original changed'}
        }
        if ([IO.File]::Exists("$state\open-v1\nisaba.json")) {throw 'Stale descriptor'}
        Write-Output "$cpu concurrent launches, relative paths, duplicates, folder, clean exit OK"
    } finally {
        foreach ($p in $started) {
            if (!$p.HasExited) { $p.Kill() }
            $p.Dispose()
        }
    }
}
