# Run with .\scripts\wait-log.test.ps1 in Windows PowerShell.
$ErrorActionPreference = 'Stop'
$wait = Join-Path $PSScriptRoot 'wait-log.ps1'
$log = Join-Path ([IO.Path]::GetTempPath()) ("ft wait {0}.log" -f [Guid]::NewGuid())
$writer = [PowerShell]::Create()
try {
    [IO.File]::WriteAllText($log, ('a' * 8191) + '[ok]')
    & $wait $log '[ok]' 5
    try {
        & $wait $log '[OK]' 1
        throw 'A case-sensitive literal should not match'
    } catch {
        if ($_.Exception.Message -notlike 'Timed out*') { throw }
    }

    [IO.File]::Delete($log)
    [void]$writer.AddScript({
        param($path)
        Start-Sleep -Milliseconds 300
        [IO.File]::WriteAllText($path, 'fi')
        Start-Sleep -Milliseconds 200
        [DateTime]::UtcNow
        [IO.File]::AppendAllText($path, 'nished')
    }).AddArgument($log)
    $task = $writer.BeginInvoke()
    & $wait $log 'finished' 10
    $seen = [DateTime]::UtcNow
    $written = $writer.EndInvoke($task)[0]
    Write-Host "Marker detected within $([Math]::Ceiling(($seen - $written).TotalMilliseconds)) ms of starting the final write"
} finally {
    $writer.Dispose()
    [IO.File]::Delete($log)
}
