param([switch]$CheckLanguages)
$ErrorActionPreference="Stop"
$project = Split-Path -Parent $PSScriptRoot
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
foreach ($cpu in "arm64","x64") {
    $state = "$env:TEMP\nisaba-$cpu-$([guid]::NewGuid())"
    $exe = "$project\builds\nisaba-windows-$cpu-dev.exe"
    $info = [Diagnostics.ProcessStartInfo]::new($exe)
    $info.UseShellExecute = $false
    $info.WorkingDirectory = $env:TEMP
    $info.EnvironmentVariables["NISABA_STATE_DIR"] = $state
    $folder = "$state\test folder"
    [IO.Directory]::CreateDirectory($folder) | Out-Null
    $file = "$folder\check.txt"
    $csv = "$folder\orders.TXT"
    $tsv = "$folder\stock.txt"
    [IO.File]::WriteAllText($file, "Hello, world." + [Environment]::NewLine + "Goodbye, everyone.")
    [IO.File]::WriteAllText($csv, 'id,name' + [Environment]::NewLine + '001,"one,two"')
    [IO.File]::WriteAllText($tsv, "sku" + [char]9 + "price" + [Environment]::NewLine + "123" + [char]9 + "1,000")
    $info.EnvironmentVariables["NISABA_RECOVERY"] = "1"
    $info.Arguments = '"' + $folder + '" "' + $file + '" "' + $csv + '" "' + $tsv + '"'
    $phases = @("open", "restore")
    if ($CheckLanguages) { $phases += @("ja", "en", "zh-CN", "ko") }
    foreach ($phase in $phases) {
        if ($phase -ne "open") { $info.Arguments = "" }
        if ($phase -notin @("open", "restore")) {
            # Use ASCII source so Windows PowerShell works with any local code page.
            $json = '{"version":1,"margin":"chars","ruler":"column","guide":0,"visible":false,"marks":["space"],"options":{"language":"' + $phase + '"}}'
            [IO.File]::WriteAllText("$state\display.json", $json, [Text.UTF8Encoding]::new($false))
        }
        Write-Output "$cpu $phase"
        $p = [Diagnostics.Process]::Start($info)
        try {
            for ($i=0; $i -lt 100; $i++) {
                Start-Sleep -Milliseconds 120
                $p.Refresh()
                if ($p.HasExited -or $p.MainWindowHandle -ne 0) { break }
            }
            Start-Sleep -Seconds 1
            $p.Refresh()
            if ($p.HasExited) { throw "Early exit $($p.ExitCode)" }
            Write-Output "$cpu pid=$($p.Id) hwnd=$($p.MainWindowHandle) title=$($p.MainWindowTitle) responding=$($p.Responding)"
            if (!$p.MainWindowHandle.ToInt64()) {throw "No window"}
            $window = [Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle).Current
            Write-Output "Rect=$($window.BoundingRectangle) offscreen=$($window.IsOffscreen) class=$($window.ClassName)"
            if (!$p.Responding -or $window.IsOffscreen -or $window.BoundingRectangle.Width -lt 500 -or $p.MainWindowTitle -notlike "nisaba *") {throw "No visible editor"}
            $suffix = switch ($phase) {
                "ja" { "\u30d7\u30ec\u30d3\u30e5\u30fc\u7248$" }
                "en" { "Preview$" }
                "zh-CN" { "\u9884\u89c8\u7248$" }
                "ko" { "\ubbf8\ub9ac \ubcf4\uae30$" }
                default { "" }
            }
            if ($p.MainWindowTitle -cnotmatch $suffix) { throw "Wrong UI language on $phase" }
            if (!$p.CloseMainWindow() -or !$p.WaitForExit(6000)) {throw "Quit failed"}
            if ($p.ExitCode -ne 0) { throw "Unclean exit" }
            Write-Output "Exited $($p.ExitCode)"
            Write-Output "test directory $state"
            $lines = [IO.File]::ReadAllLines("$state\recovery\session.v1")
            if ($lines.Length -ne 5 -or !$lines[1].Contains('"sidebar":true')) { throw "Missing folder or documents" }
            $expected = @("Text", "Csv", "Tsv")
            for ($n=0; $n -lt $expected.Length; $n++) {
                $row = $lines[$n+2].Split([char]9, 2)[1] | ConvertFrom-Json
                if ($row[1].view.mode -cne $expected[$n] -or $row[1].document.body -ne "Saved") {
                    throw "Expected saved $($expected[$n]) tab on $phase"
                }
            }
            Write-Output "Folder and TXT modes OK (Text, Csv, Tsv)"
        } finally {
            if (!$p.HasExited) { $p.Kill() }
        }
    }
}
