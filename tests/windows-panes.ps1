param([switch]$CheckDisplay)
$ErrorActionPreference = "Stop"
if ($CheckDisplay) {
    Add-Type -Namespace Nisaba -Name NativeWindow -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll", SetLastError=true)]
public static extern bool SetWindowPos(System.IntPtr window, System.IntPtr after, int x, int y, int width, int height, uint flags);
'@
}
$project = Split-Path -Parent $PSScriptRoot
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$utf8 = [Text.UTF8Encoding]::new($false)
$sha = [Security.Cryptography.SHA256]::Create()
function New-JournalLine([string]$json) {
    $hash = [BitConverter]::ToString($sha.ComputeHash($utf8.GetBytes($json))).Replace('-','').ToLowerInvariant()
    return $hash + [char]9 + $json
}
foreach ($cpu in "arm64","x64") {
    $state = "$env:TEMP\nisaba-panes-$cpu-$([guid]::NewGuid())"
    $info = [Diagnostics.ProcessStartInfo]::new("$project\builds\nisaba-windows-$cpu-dev.exe")
    $info.UseShellExecute = $false
    $info.WorkingDirectory = $env:TEMP
    $info.EnvironmentVariables["NISABA_STATE_DIR"] = $state
    $info.EnvironmentVariables["NISABA_SEERE_DIR"] = $state
    $info.EnvironmentVariables["NISABA_RECOVERY"] = "1"
    [IO.Directory]::CreateDirectory($state) | Out-Null
    $file = "$state\pane-test.txt"
    [IO.File]::WriteAllText($file, '{"food":"wheat","list":[1,2]}')
    $paged = "$state\pane-large.txt"
    [IO.File]::WriteAllText($paged, ('0123456789abcdef' * 655360))
    $path = "$state\recovery\session.v1"
    foreach ($phase in 'seed','split','restore','interrupt','recover') {
        if ($phase -eq 'seed') {
            $info.Arguments = '"' + $file + '" "' + $paged + '"'
        } elseif ($phase -eq 'split') {
            $info.Arguments = ''
            $scratch = '{"window":{"cursor":{"anchor":0,"head":0,"scroll":null},"member":{"id":0,"order":0,"pinned":true,"active":false}}}'
            $extra = '{"split":{"below":true,"percent":60,"cursor":{"anchor":3,"head":5,"scroll":null},"focused":false},"window":{"cursor":{"anchor":10,"head":12,"scroll":null},"placement":null,"member":{"id":0,"order":1,"pinned":false,"active":true,"workspace":{"sidebar":true,"width":280},"split":{"below":false,"percent":45,"cursor":{"anchor":18,"head":18,"scroll":null},"focused":false}},"format":{"mode":"Markdown","markdown":"Split","outline":false,"header":null,"simple":false,"tree":{"layout":"Tree","folded":[]}}},"others":[{"cursor":{"anchor":9,"head":9,"scroll":null},"member":{"id":2,"order":0,"pinned":false,"active":true},"format":{"mode":"Json","markdown":"Split","outline":false,"header":null,"simple":false,"tree":{"layout":"Tree","folded":[]}}}]}'
            $page = '{"window":{"cursor":{"anchor":10000000,"head":10000000,"scroll":null},"page":{"start":9950000,"end":10010000},"member":{"id":1,"order":0,"pinned":false,"active":true,"workspace":{"sidebar":false},"split":{"below":true,"percent":55,"cursor":{"anchor":0,"head":0,"scroll":null},"focused":false}},"format":{"mode":"Csv","markdown":"Split","outline":false,"header":1,"simple":false,"tree":{"layout":"Tree","folded":[]}}}}'
            $views = @($scratch,$extra,$page)
            foreach ($i in 1,2,3) {
                $json = $lines[$i].Substring(65).Replace('"view":{','"view":{"extra":'+$views[$i-1]+',')
                $lines[$i] = New-JournalLine $json
            }
            [IO.File]::WriteAllText($path, [string]::Join([char]10,$lines)+[char]10, $utf8)
        }
        if ($phase -eq 'interrupt') {
            # Use synthetic unsaved content in the pinned shared scratch tab.
            $raw = $lines[1].Substring(65).Replace('"dirty":false','"dirty":true').Replace('"text":""','"text":"unsaved-314"')
            if (!$raw.Contains('unsaved-314')) {throw 'Missing scratch body'}
            $lines[1] = New-JournalLine $raw
            [IO.File]::WriteAllText($path, [string]::Join([char]10,$lines)+[char]10, $utf8)
        }
        $stamp = [IO.File]::GetLastWriteTimeUtc($path)
        $p = [Diagnostics.Process]::Start($info)
        try {
            $filter = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ProcessIdProperty, $p.Id)
            $count = if ($phase -eq 'seed') {1} else {4}
            for ($i=0; $i -lt 80; $i++) {
                Start-Sleep -Milliseconds 200
                if ($p.HasExited) {throw "Early exit $($p.ExitCode)"}
                $all = [Windows.Automation.AutomationElement]::RootElement.FindAll([Windows.Automation.TreeScope]::Children,$filter)
                $visible = @($all | Where-Object { $_.Current.Name -like 'nisaba *' -and !$_.Current.IsOffscreen -and $_.Current.BoundingRectangle.Width -gt 300 })
                if ($visible.Count -eq $count) {break}
            }
            foreach ($win in $visible) {
                Write-Output "$cpu $phase Rect=$($win.Current.BoundingRectangle) $($win.Current.Name)"
            }
            if ($visible.Count -ne $count -or !$p.Responding) {throw "$cpu $phase missing windows"}
            if ($phase -in 'interrupt','recover') {
                # The unsaved marker can appear after the initial title. Verify the
                # recovered text below, independently of the frame geometry.
                $frames = @($visible | ForEach-Object {
                    "$($_.Current.Name -replace ' \u25cf','') $($_.Current.BoundingRectangle)"
                } | Sort-Object)
                if ($phase -eq 'interrupt') {
                    $previous = $frames
                } elseif (Compare-Object $previous $frames) {
                    throw 'Window positions changed across interruption'
                }
                for ($tick=0; $tick -lt 80; $tick++) {
                    Start-Sleep -Milliseconds 200
                    if ([IO.File]::GetLastWriteTimeUtc($path) -gt $stamp) { break }
                }
                if ($tick -eq 80) {throw "No checkpoint on $phase"}
                $lines = [IO.File]::ReadAllLines($path)
                $head = ConvertFrom-Json -InputObject $lines[0].Substring(65)
                $memo = (ConvertFrom-Json -InputObject $lines[1].Substring(65))[1]
                if ($head.clean_exit -or $head.count -ne 3 -or $head.layout.windows.Count -ne 3) {throw 'Lost recovery header'}
                if (!$memo.view.extra.window.member.pinned -or !$memo.document.body.Captured.dirty -or $memo.document.body.Captured.text -ne 'unsaved-314') {throw 'Lost shared unsaved tab'}
                if ([IO.File]::ReadAllText($file) -ne '{"food":"wheat","list":[1,2]}') {throw 'Original changed'}
                if ($CheckDisplay -and $phase -eq 'interrupt') {
                    $handles = @($visible | ForEach-Object {
                        "$($_.Current.NativeWindowHandle) $($_.Current.BoundingRectangle)"
                    } | Sort-Object)
                    # Move only the windows created for this isolated profile.
                    # Retain z-order, size and activation. Leave the desktop alone.
                    foreach ($win in $visible) {
                        if ($win.Current.ProcessId -ne $p.Id) {throw 'Unexpected process'}
                        $hwnd = [IntPtr]$win.Current.NativeWindowHandle
                        if (![Nisaba.NativeWindow]::SetWindowPos($hwnd, [IntPtr]::Zero, -23000, -23000, 0, 0, 0x15)) {
                            throw 'Failed to move synthetic window'
                        }
                    }
                    Start-Sleep -Milliseconds 1100
                    $after = @($visible | ForEach-Object {
                        "$($_.Current.NativeWindowHandle) $($_.Current.BoundingRectangle)"
                    } | Sort-Object)
                    if ($p.HasExited -or !$p.Responding -or (Compare-Object $handles $after)) {
                        throw "Off-screen window did not return to its last usable position: $after"
                    }
                    Write-Output "$cpu live off-screen recovery passed for all four windows"
                    $min = $visible[0].GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern)
                    $max = $visible[1].GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern)
                    $min.SetWindowVisualState([Windows.Automation.WindowVisualState]::Minimized)
                    $max.SetWindowVisualState([Windows.Automation.WindowVisualState]::Maximized)
                    Start-Sleep -Milliseconds 800
                    if ($min.Current.WindowVisualState -ne 'Minimized' -or $max.Current.WindowVisualState -ne 'Maximized') {
                        throw 'Display check changed a minimized or maximized window'
                    }
                    $max.SetWindowVisualState([Windows.Automation.WindowVisualState]::Normal)
                    $min.SetWindowVisualState([Windows.Automation.WindowVisualState]::Normal)
                    Start-Sleep -Milliseconds 1100
                    $restored = @($visible | ForEach-Object {
                        "$($_.Current.NativeWindowHandle) $($_.Current.BoundingRectangle)"
                    } | Sort-Object)
                    if (Compare-Object $handles $restored) {throw "Normal frames changed after restore: $restored"}
                    Write-Output "$cpu minimize, maximize and restore OK"
                }
                $p.Kill()
                if (!$p.WaitForExit(6000)) {throw 'Synthetic test process did not exit'}
                Write-Output "$cpu $phase four windows with a single unsaved pinned note, original intact"
                continue
            }
            Start-Sleep -Milliseconds 1700
            $main = @($visible | Where-Object { $_.Current.Name -notlike '*pane-*.txt*' })
            if ($main.Count -ne 1) {throw 'Expected one main window'}
            $main[0].GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close()
            if (!$p.WaitForExit(6000) -or $p.ExitCode -ne 0) {throw 'Failed to close both windows'}
            $lines = [IO.File]::ReadAllLines($path)
            if ($lines.Length -ne 4 -or !$lines[2].Contains('"body":"Saved"')) {throw 'Expected one file and a scratch tab'}
            if ($phase -ne 'seed') {
                $record = ConvertFrom-Json -InputObject $lines[2].Substring(65)
                $saved = $record[1].view.extra
                if ($saved.split.percent -ne 60 -or !$saved.split.below -or $saved.split.cursor.head -ne 5 -or $saved.window.cursor.head -ne 12 -or !$saved.window.placement) {throw "Lost pane state $($lines[2])"}
                $scratch = (ConvertFrom-Json -InputObject $lines[1].Substring(65))[1].view.extra.window.member
                $large = (ConvertFrom-Json -InputObject $lines[3].Substring(65))[1]
                $other = $large.view.extra.window
                if (!$scratch.pinned -or $scratch.order -ne 0 -or $scratch.id -ne $saved.window.member.id -or $saved.window.member.order -ne 1 -or !$saved.window.member.active -or !$saved.window.member.workspace.sidebar -or $saved.window.member.workspace.width -ne 280) {throw "Lost local strip or sidebar"}
                if ($other.member.id -eq $scratch.id -or $other.member.workspace.sidebar -or !$other.placement -or $other.cursor.head -ne 10000000 -or $other.page.start -ne 9950000 -or $large.document.body.Stream.consumed -ne 10485760) {throw "Lost streamed view $($lines[3])"}
                $md = $saved.window
                $tree = $saved.others[0]
                if ($md.format.mode -ne 'Markdown' -or $md.member.split.percent -ne 45 -or $md.member.split.below -or $md.member.split.cursor.head -ne 18) {throw 'Lost Markdown split'}
                if ($tree.format.mode -ne 'Json' -or $tree.format.tree.layout -ne 'Tree' -or $tree.member.id -eq $md.member.id -or !$tree.placement) {throw 'Lost JSON tree'}
                if ($other.format.mode -ne 'Csv' -or $other.format.header -ne 1 -or !$other.member.split.below -or $other.member.split.percent -ne 55 -or $other.member.split.page.start -ne 0) {throw 'Lost streamed table or split'}
                Write-Output "$cpu $phase four windows, independent Markdown and JSON views, streamed CSV and split positions recorded"
            }
        } finally {
            if (!$p.HasExited) { $p.Kill() }
        }
    }
}
