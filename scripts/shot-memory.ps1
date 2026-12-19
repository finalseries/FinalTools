# Run under the desktop lock with the acceptance example and its matching helper.
param([string]$Exe = "target\release\examples\shot-measure.exe")
$ErrorActionPreference = 'Stop'
$start = New-Object System.Diagnostics.ProcessStartInfo
$start.FileName = (Resolve-Path -LiteralPath $Exe).Path
$start.Arguments = 'idle'
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $true
$start.CreateNoWindow = $true
$driver = [Diagnostics.Process]::Start($start)
try {
    $line = $driver.StandardOutput.ReadLine()
    if ($line -notmatch '^idle pid=(\d+)$') { throw 'No idle helper' }
    $helper = Get-Process -Id $Matches[1]
    if ($helper.ProcessName -ne 'ft-screenshot') { throw 'Unexpected child process' }
    Write-Output $line
    foreach ($sample in 1..3) {
        Start-Sleep -Seconds 2
        $perf = Get-CimInstance -ClassName Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($helper.Id)"
        $helper.Refresh()
        if ($helper.HasExited -or $null -eq $perf.WorkingSetPrivate) { throw 'No private working set sample' }
        "sample $sample private bytes=$($helper.PrivateMemorySize64) working set=$($helper.WorkingSet64) private working set=$($perf.WorkingSetPrivate) bytes"
    }
    if (-not $driver.WaitForExit(35000) -or $driver.ExitCode -ne 0) { throw 'Idle measurement failed' }
    $driver.StandardOutput.ReadToEnd().Trim()
} finally {
    # Closing the writer also ends the helper if sampling failed.
    if (-not $driver.HasExited) { $driver.Kill(); $null = $driver.WaitForExit(2000) }
    $driver.Dispose()
}
