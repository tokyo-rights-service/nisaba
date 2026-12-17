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
    [IO.File]::WriteAllText($file, "test")
    $info.EnvironmentVariables["NISABA_RECOVERY"] = "1"
    $info.Arguments = '"' + $folder + '" "' + $file + '"'
    foreach ($phase in "open", "restore") {
        if ($phase -eq "restore") { $info.Arguments = "" }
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
            if (!$p.CloseMainWindow() -or !$p.WaitForExit(6000)) {throw "Quit failed"}
            if ($p.ExitCode -ne 0) { throw "Unclean exit" }
            Write-Output "Exited $($p.ExitCode)"
            Write-Output "test directory $state"
            $lines = [IO.File]::ReadAllLines("$state\recovery\session.v1")
            if ($lines.Length -ne 3 -or !$lines[1].Contains('"sidebar":true') -or !$lines[2].Contains('"body":"Saved"')) { throw "Missing folder or document" }
            Write-Output "Folder and document recorded"
        } finally {
            if (!$p.HasExited) { $p.Kill() }
        }
    }
}
