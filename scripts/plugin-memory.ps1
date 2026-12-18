# Drives `ft-plugin-host`'s `measure` example (docs/08-plugins/design.md, section 6) and samples its private bytes
# and working set at each phase. The example waits for a line on stdin between phases.
#
#   scripts\plugin-memory.ps1 -Exe target\release\examples\measure.exe -MiB 16
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [int]$MiB = 16,
    [string]$Wasm = ""
)
$ErrorActionPreference = "Stop"
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = (Resolve-Path $Exe).Path
$psi.Arguments = "$MiB $Wasm".Trim()
$psi.UseShellExecute = $false
$psi.RedirectStandardInput = $true
$psi.RedirectStandardOutput = $true
$p = [System.Diagnostics.Process]::Start($psi)
"$MiB MiB file, exe $([math]::Round((Get-Item $psi.FileName).Length / 1KB)) KB"
while (-not $p.StandardOutput.EndOfStream) {
    $line = $p.StandardOutput.ReadLine()
    if ($line -like "phase *") {
        Start-Sleep -Milliseconds 300
        $p.Refresh()
        "{0,-48} private {1,8:N0} KB  working set {2,8:N0} KB" -f $line, ($p.PrivateMemorySize64 / 1KB), ($p.WorkingSet64 / 1KB)
        $p.StandardInput.WriteLine("")
    } elseif ($line -like "time *") {
        "  $line"
    }
}
$p.WaitForExit()
