# Run as a separate process with the freshly built ARM64 desktop test executable.
param([Parameter(Mandatory=$true)][string]$Tests)
$ErrorActionPreference = "Stop"
$project = Split-Path -Parent $PSScriptRoot
& $tests "bridge::" "seere::" "preferences::" --test-threads=1
if ($LASTEXITCODE -ne 0) {throw "Failed tests"}
foreach ($cpu in "arm64","x64") {
    $state = "$env:TEMP\nisaba-$cpu-$([guid]::NewGuid())"
    $dir = "$project\builds\paired-$cpu"
    [IO.Directory]::CreateDirectory($state) | Out-Null
    [IO.File]::WriteAllText("$state\paired-test","test")
    $env:NISABA_SEERE_DIR=$state
    $env:NISABA_STATE_DIR="$state\state"
    $env:LOCALAPPDATA=$state
    $list=@()
    try {
        foreach ($name in "nisaba","seere") {
            $info = [Diagnostics.ProcessStartInfo]::new("$dir\$name.exe")
            $info.UseShellExecute = $false
            $info.WorkingDirectory = $env:TEMP
            $p=[Diagnostics.Process]::Start($info)
            $list+=$p
            for ($i=0; $i -lt 100; $i++) {
                Start-Sleep -Milliseconds 150
                $p.Refresh()
                if ($p.HasExited -or ($p.MainWindowHandle -ne 0 -and [IO.File]::Exists("$state\nisaba-seere-v1\$name.json"))) { break }
            }
            if ($p.HasExited -or $p.MainWindowHandle -eq 0 -or !$p.Responding) {throw "$name failed to start $cpu"}
            Write-Output "$cpu $name pid=$($p.Id) hwnd=$($p.MainWindowHandle) responding=$($p.Responding)"
        }
        & $tests --ignored --exact "seere::tests::paired_receivers" --nocapture
        if ($LASTEXITCODE -ne 0) {throw "Failed paired tests $cpu"}
        Start-Sleep -Seconds 2
        foreach ($p in $list) {
            $p.Refresh()
            Write-Output "closing $($p.ProcessName) pid=$($p.Id) hwnd=$($p.MainWindowHandle) resp=$($p.Responding)"
            if (!$p.CloseMainWindow() -or !$p.WaitForExit(12000)) {throw "Quit failed"}
            if ($p.ExitCode -ne 0) { throw "Unclean exit" }
        }
        $lines=[IO.File]::ReadAllLines("$state\state\recovery\session.v1")
        if ($lines.Length -ne 3) {throw "Unexpected number of session lines $($lines.Length)"}
        $record=($lines[2].Substring(65)|ConvertFrom-Json)[1]
        Write-Output "$cpu received, mode=$($record.view.mode) head=$($record.view.head) anchor=$($record.view.anchor) header=$($record.view.linked_header)"
        if ($record.view.mode -ne "Csv" -or $record.view.anchor -ne 56 -or $record.view.head -ne 53 -or $record.view.linked_header -ne 1){throw "wrong position"}
    } finally {
        foreach($p in $list){ if (!$p.HasExited) {$p.Kill()} }
    }
}
