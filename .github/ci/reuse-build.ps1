# Lets cargo reuse the workspace crates that the cached build compiled, when their sources did not change.
#
# Cargo decides whether a crate it compiled is still fresh by the modification times of its source files: a source
# newer than the compiled output means "rebuild". A fresh checkout gives every file the time of the checkout, so
# every workspace crate is rebuilt in every run, even when the change touched one crate. The dependency crates are
# not affected (cargo checks them by version), which is why the cache helped with them only.
#
# This script runs after the cache is restored and before the build. The cache carries the listing of the tree it
# was built from (`.ci-cache/tree`, `git ls-tree -r HEAD`: the blob hash of every tracked file). Every tracked file
# whose blob is the same now gets an old modification time, so that the compiled output is newer; every file whose
# blob differs or that the listing does not have gets the current time, so that cargo rebuilds its crate and
# everything that depends on it (cargo chains fingerprints). A deleted file is missing, which cargo treats as a
# change. Nothing is decided here: cargo's own freshness rule does the deciding, on times that now mean "changed
# since the cached build or not". Without a listing nothing is touched and cargo rebuilds everything, as before.
$ErrorActionPreference = 'Continue'
$meta = '.ci-cache'
$listing = Join-Path $meta 'tree'

$now = @(git ls-tree -r --full-tree HEAD)
if ($LASTEXITCODE -ne 0 -or $now.Count -eq 0) { Write-Host "::error::git ls-tree failed"; exit 1 }

if (Test-Path $listing) {
    $was = @{}
    foreach ($line in Get-Content $listing) {
        # "<mode> <type> <hash>\t<path>"
        $tab = $line.IndexOf("`t")
        if ($tab -gt 0) { $was[$line.Substring($tab + 1)] = $line.Substring(0, $tab) }
    }
    $old = [datetime]::new(2000, 1, 1, 0, 0, 0, [DateTimeKind]::Utc)
    $fresh = (Get-Date).ToUniversalTime().AddMinutes(1)
    $kept = 0
    $changed = @()
    foreach ($line in $now) {
        $tab = $line.IndexOf("`t")
        if ($tab -le 0) { continue }
        $path = $line.Substring($tab + 1)
        $blob = $line.Substring(0, $tab)
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { continue }
        $item = Get-Item -LiteralPath $path -Force
        if ($was.ContainsKey($path) -and $was[$path] -eq $blob) {
            $item.LastWriteTimeUtc = $old
            $kept++
        } else {
            $item.LastWriteTimeUtc = $fresh
            $changed += $path
        }
    }
    Write-Host "against the cached build: $($changed.Count) files changed (their crates are rebuilt), $kept unchanged"
    $changed | Select-Object -First 60 | ForEach-Object { Write-Host "  changed: $_" }
} else {
    Write-Host "no listing of a cached build; everything is rebuilt"
}

# What a run that saves the cache records for the next one: the tree that is built now.
New-Item -ItemType Directory -Force $meta | Out-Null
$now | Set-Content -Encoding utf8 $listing
exit 0
