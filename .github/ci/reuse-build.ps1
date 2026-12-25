# Lets cargo reuse the workspace crates that the cached build compiled, when their sources did not change.
#
# Cargo decides whether a crate it compiled is still fresh by the modification times of its source files: a source
# newer than the compiled output means "rebuild". A fresh checkout gives every file the time of the checkout, so
# every workspace crate is rebuilt in every run, even when the change touched one crate. The dependency crates are
# not affected (cargo checks them by version), which is why the cache helped with them only.
#
# Two calls per job. The first runs after the cache is restored and before the build: the cache carries the listing
# of the checkout the cached build compiled (`.ci-cache/tree`: the SHA-256 of every tracked file's bytes on disk,
# so line-ending filters and the like are seen). Every tracked file whose bytes are the same gets an old modification
# time, so that the compiled output is newer; every file whose bytes differ or that the listing does not have gets
# the current time, newer than the cached output and older than this run's build, so that cargo rebuilds its crate
# and everything that depends on it (cargo chains fingerprints) and keeps that build afterwards.
# A deleted file is missing, which cargo treats as a change. Nothing is decided here: cargo's own freshness rule
# does the deciding, on times that now mean "changed since the cached build or not". Without a listing nothing is
# touched and cargo rebuilds everything, as before.
#
# The listing is removed before anything else and written again (`-Record`) only after the build and the tests
# succeeded, so that a cache saved after a failure anywhere in the job, which may hold a half-finished or
# differently built output, carries no listing and the next run rebuilds everything. Any error stops the script: a
# file that could not be read or dated leaves nothing wrongly dated, and an error while recording leaves no
# listing, so cargo rebuilds (the step fails and says why).
[CmdletBinding()]
param(
    # Write the listing of the tree that was just built, instead of dating files.
    [switch] $Record
)
$ErrorActionPreference = 'Stop'
$meta = '.ci-cache'
$listing = Join-Path $meta 'tree'

# Read the listing and remove it before anything else, so that whatever happens later in this job, a cache saved
# from it holds no listing unless -Record wrote a new one at the end.
$was = @{}
if (-not $Record) {
    if (-not (Test-Path -LiteralPath $listing)) {
        Write-Host "no listing of a cached build; everything is rebuilt"
        exit 0
    }
    foreach ($line in Get-Content -Encoding utf8 $listing) {
        $tab = $line.IndexOf("`t")
        if ($tab -gt 0) { $was[$line.Substring($tab + 1)] = $line.Substring(0, $tab) }
    }
    Remove-Item -LiteralPath $listing -Force
}

[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$paths = @(((git ls-files -z) -join '') -split "`0" | Where-Object { $_ -ne '' })
if ($LASTEXITCODE -ne 0 -or $paths.Count -eq 0) { Write-Host "::error::git ls-files failed"; exit 1 }

# "<sha256 of the bytes on disk>\t<path>" for every tracked file that exists.
$sha = [System.Security.Cryptography.SHA256]::Create()
$now = @{}
foreach ($path in $paths) {
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { continue }
    $bytes = [System.IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $path).ProviderPath)
    $now[$path] = [System.BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-', '')
}

if ($Record) {
    New-Item -ItemType Directory -Force $meta | Out-Null
    try {
        $now.GetEnumerator() | Sort-Object -Property Key | ForEach-Object { "$($_.Value)`t$($_.Key)" } | Set-Content -Encoding utf8 $listing
    } catch {
        if (Test-Path -LiteralPath $listing) { Remove-Item -LiteralPath $listing -Force }
        throw
    }
    Write-Host "recorded $($now.Count) files for the next run"
    exit 0
}

$old = [datetime]::new(2000, 1, 1, 0, 0, 0, [DateTimeKind]::Utc)
$fresh = (Get-Date).ToUniversalTime()
$kept = 0
$changed = @()
foreach ($path in $now.Keys) {
    $item = Get-Item -LiteralPath $path -Force
    if ($was.ContainsKey($path) -and $was[$path] -eq $now[$path]) {
        $item.LastWriteTimeUtc = $old
        $kept++
    } else {
        $item.LastWriteTimeUtc = $fresh
        $changed += $path
    }
}
Write-Host "against the cached build: $($changed.Count) files changed (their crates are rebuilt), $kept unchanged"
$changed | Sort-Object | Select-Object -First 60 | ForEach-Object { Write-Host "  changed: $_" }
exit 0
