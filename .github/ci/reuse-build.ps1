# Lets cargo reuse the workspace crates that the cached build compiled, when their sources did not change.
#
# Cargo decides whether a crate it compiled is still fresh by the modification times of its source files: a source
# newer than the compiled output means "rebuild". A fresh checkout gives every file the time of the checkout, so
# every workspace crate is rebuilt in every run, even when the change touched one crate. The dependency crates are
# not affected (cargo checks them by version), which is why the cache helped with them only.
#
# Two calls per job. The first runs after the cache is restored and before the build: the cache carries the listing
# of the checkout the cached build compiled (`.ci-cache/tree`: for every tracked file the SHA-256 of its bytes on
# disk, so line-ending filters and the like are seen, and the time its bytes last changed, as far as the listings
# go back). Every tracked file whose bytes are the same gets that time back, so that any output compiled from it
# later is newer; every file whose bytes differ or that the listing does not have gets the current time, newer than
# the cached output and older than this run's build, so that cargo rebuilds its crate and everything that depends
# on it (cargo chains fingerprints) and keeps that build afterwards. A deleted file is missing, which cargo treats
# as a change; a new source file dates its whole crate, since cargo's lists do not know it. Nothing is decided here: cargo's own freshness rule does the deciding, on times that now mean "when
# this file last changed". Without a listing every file gets the current time, so that whatever the cache holds is
# older than the sources and cargo rebuilds everything, as before.
#
# The time of the last change, rather than a fixed old date, is what makes an output that the cache still holds
# from an earlier build, of a file that changed while nothing was compiled from it (a test target that was disabled
# and enabled again, a target behind a feature), older than its source, so that cargo rebuilds it instead of
# running it.
#
# The listing is removed before anything else and written again (`-Record`) only after the build and the tests
# succeeded, so that a cache saved after a failure anywhere in the job, which may hold a half-finished or
# differently built output, carries no listing and the next run rebuilds everything. What is recorded is the tree
# the build compiled: the first call keeps the listing it would record (`.ci-cache/tree.before`), and `-Record`
# hashes the tree again and records nothing when any tracked file changed in between (a test that rewrites a
# fixture that `include_str!` compiles in, for example), since the compiled output would then not match the listed
# sources. Any error stops the script: a file that could not be read or dated leaves nothing wrongly dated, and an
# error while recording leaves no listing, so cargo rebuilds (the step fails and says why).
[CmdletBinding()]
param(
    # Write the listing of the tree that was just built, instead of dating files.
    [switch] $Record
)
$ErrorActionPreference = 'Stop'
$meta = '.ci-cache'
$listing = Join-Path $meta 'tree'
$snapshot = Join-Path $meta 'tree.before'

# One line per file: "<sha256>\t<time the bytes last changed, UTC file time>\t<path>".
function Read-Listing([string] $file) {
    $map = @{}
    foreach ($line in Get-Content -Encoding utf8 $file) {
        $parts = $line.Split("`t", 3)
        if ($parts.Count -eq 3) { $map[$parts[2]] = @{ Hash = $parts[0]; Time = [long]$parts[1] } }
    }
    return $map
}
function Write-Listing([string] $file, [hashtable] $map) {
    New-Item -ItemType Directory -Force $meta | Out-Null
    try {
        $map.GetEnumerator() | Sort-Object -Property Key | ForEach-Object { "$($_.Value.Hash)`t$($_.Value.Time)`t$($_.Key)" } | Set-Content -Encoding utf8 $file
    } catch {
        if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file -Force }
        throw
    }
}

# Read the listing and remove it before anything else, so that whatever happens later in this job, a cache saved
# from it holds no listing unless -Record wrote a new one at the end. A snapshot that a failed job left behind goes
# with it.
$was = @{}
if (-not $Record) {
    if (Test-Path -LiteralPath $listing) {
        $was = Read-Listing $listing
        Remove-Item -LiteralPath $listing -Force
    }
    if (Test-Path -LiteralPath $snapshot) { Remove-Item -LiteralPath $snapshot -Force }
}

[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$paths = @(((git ls-files -z) -join '') -split "`0" | Where-Object { $_ -ne '' })
if ($LASTEXITCODE -ne 0 -or $paths.Count -eq 0) { Write-Host "::error::git ls-files failed"; exit 1 }

# The SHA-256 of the bytes on disk of every tracked file that exists.
$sha = [System.Security.Cryptography.SHA256]::Create()
$now = @{}
foreach ($path in $paths) {
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { continue }
    $bytes = [System.IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $path).ProviderPath)
    $now[$path] = [System.BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-', '')
}

if ($Record) {
    if (-not (Test-Path -LiteralPath $snapshot)) {
        Write-Host "::error::no snapshot of the tree before the build; this script must run without -Record before the build"
        exit 1
    }
    $before = Read-Listing $snapshot
    $differ = @(@($before.Keys) + @($now.Keys) | Sort-Object -Unique | Where-Object { -not $before.ContainsKey($_) -or $before[$_].Hash -ne $now[$_] })
    if ($differ.Count -gt 0) {
        Remove-Item -LiteralPath $snapshot -Force
        Write-Host "::warning::$($differ.Count) tracked files changed during the build or the tests, so the build is not recorded and the next run rebuilds everything"
        $differ | Select-Object -First 60 | ForEach-Object { Write-Host "  changed during the job: $_" }
        exit 0
    }
    Move-Item -LiteralPath $snapshot -Destination $listing -Force
    Write-Host "recorded $($before.Count) files for the next run"
    exit 0
}

# A new source file is not in the dependency lists cargo wrote for the cached output, so cargo cannot see that it
# matters (`foo/mod.rs` added next to `foo.rs` fails a clean build, which an output compiled before it would not
# show). Every file of the crates that gain a `.rs` file is therefore dated as changed. A file belongs to the
# nearest directory up with a Cargo.toml; a new file also counts for an outer crate whose own sources share the
# top-level directory under it with the new file (a module tree descends from the crate's root files, so
# `src/foo/mod.rs` can be reached by an outer `src/main.rs`, but a file under `crates/` cannot be reached by a root
# crate without sources there); a file under no crate dates everything. Paths compare without case, as the file
# system does.
function Test-Rust([string] $path) { return $path.EndsWith('.rs', [System.StringComparison]::OrdinalIgnoreCase) }
$crateDirs = @($now.Keys | Where-Object { $_ -eq 'Cargo.toml' -or $_.EndsWith('/Cargo.toml', [System.StringComparison]::OrdinalIgnoreCase) } | ForEach-Object { $_.Substring(0, $_.Length - 'Cargo.toml'.Length) })
# The crate directories above a path, nearest first (wrap the call in @(): PowerShell hands one back as a string).
function Get-CrateDirs([string] $path) {
    return @($crateDirs | Where-Object { $path.StartsWith($_, [System.StringComparison]::OrdinalIgnoreCase) } | Sort-Object -Property Length -Descending)
}
function Get-TopDir([string] $path, [string] $crateDir) { return $path.Substring($crateDir.Length).Split('/')[0] }
$rebuilt = @{}      # a hashtable's keys compare without case
$everything = $false
if ($was.Count -gt 0) {
    # "<crate dir>|<top-level directory>" of every source file, by its nearest crate.
    $sources = @{}
    foreach ($path in $now.Keys) {
        if (-not (Test-Rust $path)) { continue }
        $dirs = @(Get-CrateDirs $path)   # @(): one directory would otherwise come back as a string
        if ($dirs.Count -gt 0) { $sources["$($dirs[0])|$(Get-TopDir $path $dirs[0])"] = $true }
    }
    foreach ($path in $now.Keys) {
        if ($was.ContainsKey($path) -or -not (Test-Rust $path)) { continue }
        $dirs = @(Get-CrateDirs $path)   # @(): one directory would otherwise come back as a string
        if ($dirs.Count -eq 0) { $everything = $true; Write-Host "new source file $path belongs to no crate; everything is rebuilt"; continue }
        $marked = @($dirs[0]) + @($dirs | Select-Object -Skip 1 | Where-Object { $sources.ContainsKey("$_|$(Get-TopDir $path $_)") })
        foreach ($dir in $marked) { $rebuilt[$dir] = $true }
        Write-Host "new source file ${path}: the crates in '$($marked -join "', '")' are rebuilt"
    }
}

# The time of the last change of every file: kept from the listing when the bytes are the same, this run's time
# otherwise. Written as the snapshot first, so that an error below leaves no listing for the next run.
$fresh = (Get-Date).ToUniversalTime()
$next = @{}
$changed = @()
$withCrate = 0
foreach ($path in $now.Keys) {
    $nearest = @(Get-CrateDirs $path)
    if ($was.ContainsKey($path) -and $was[$path].Hash -eq $now[$path] -and -not $everything -and -not ($nearest.Count -gt 0 -and $rebuilt.ContainsKey($nearest[0]))) {
        $next[$path] = @{ Hash = $now[$path]; Time = $was[$path].Time }
    } else {
        $next[$path] = @{ Hash = $now[$path]; Time = $fresh.ToFileTimeUtc() }
        if ($was.ContainsKey($path) -and $was[$path].Hash -eq $now[$path]) { $withCrate++ } else { $changed += $path }
    }
}
Write-Listing $snapshot $next

# Dated even without a listing: a restored cache may hold output compiled after this checkout (a run of `main`
# that saved without a listing, from a failed build or an older workflow, while this run was already checked out),
# which cargo would otherwise take for newer than the sources and keep.
foreach ($path in $now.Keys) {
    (Get-Item -LiteralPath $path -Force).LastWriteTimeUtc = [datetime]::FromFileTimeUtc($next[$path].Time)
}
if ($was.Count -eq 0) {
    Write-Host "no listing of a cached build; every file is dated now, so everything is rebuilt"
    exit 0
}
Write-Host "against the cached build: $($changed.Count) files changed or new (their crates are rebuilt), $withCrate unchanged but dated with their crate, $($now.Count - $changed.Count - $withCrate) unchanged"
$changed | Sort-Object | Select-Object -First 60 | ForEach-Object { Write-Host "  changed: $_" }
exit 0
