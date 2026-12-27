<#
.SYNOPSIS
Wait for a literal, case-sensitive marker in a local, append-only UTF-8 log.
.EXAMPLE
.\scripts\wait-log.ps1 -Path $log -Marker 'job complete' -TimeoutSeconds 120
.NOTES
Use a fresh log per run. Existing text counts. The writer must flush and allow
shared reads. A match means the marker appeared. Check the job's exit status
separately. Prefer the runner's completion event when one is available.
#>
param(
    [Parameter(Mandatory)][string] $Path,
    [Parameter(Mandatory)][string] $Marker,
    [ValidateRange(1, 86400)][int] $TimeoutSeconds = 300
)
$ErrorActionPreference = 'Stop'
$file = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
$watch = [IO.FileSystemWatcher]::new([IO.Path]::GetDirectoryName($file), [IO.Path]::GetFileName($file))
$clock = [Diagnostics.Stopwatch]::StartNew()
$reader = $null
try {
    $buffer = [char[]]::new(8192)
    $tail = ''
    while ($clock.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
        if (!$reader -and [IO.File]::Exists($file)) {
            $stream = [IO.File]::Open($file, 'Open', 'Read', 'ReadWrite, Delete')
            $reader = [IO.StreamReader]::new($stream, [Text.Encoding]::UTF8)
        }
        if ($reader) {
            $count = $reader.Read($buffer, 0, $buffer.Length)
            if ($count) {
                $text = $tail + [string]::new($buffer, 0, $count)
                if ($text.Contains($Marker)) { return }
                # Carry only the possible prefix of a match across reads.
                $tail = $text.Substring([Math]::Max(0, $text.Length - $Marker.Length + 1))
                continue
            }
        }
        # Recheck even if a write raced with registration or a notification was lost.
        $remaining = 1000L * $TimeoutSeconds - $clock.ElapsedMilliseconds
        if ($remaining -gt 0) {
            [void]$watch.WaitForChanged('All', [int][Math]::Min(200L, $remaining))
        }
    }
    throw "Timed out after $TimeoutSeconds seconds waiting for a marker in $file"
} finally {
    if ($reader) { $reader.Dispose() }
    $watch.Dispose()
}
