# Decides whether a pull request can change what the headless tests do. Writes `run=true` or `run=false`, and
# `reason=...`, to $GITHUB_OUTPUT (or prints them when it is not set).
#
# Everything runs unless every changed file is inert: a documentation or licence file outside `specs/` and
# `.github/` whose name no source, manifest, build script or script of the repository mentions. The tests read
# `specs/` and some `docs/` files (`include_str!`, scans of the tree), so a mention of the file's name anywhere
# under crates/, src/, tests/, examples/, scripts/, build.rs or Cargo.toml keeps the full run. A push to main
# always runs everything, and so does a diff that cannot be listed.
#
# On a pull request the checkout is the merge of the request into its base, so the request's own changes are
# `HEAD^1..HEAD` (fetch-depth 2 makes the parent available).
$ErrorActionPreference = 'Continue'

function Out-Result([bool] $run, [string] $reason) {
    Write-Host "run=$($run.ToString().ToLower()) ($reason)"
    if ($env:GITHUB_OUTPUT) {
        "run=$($run.ToString().ToLower())" >> $env:GITHUB_OUTPUT
        "reason=$reason" >> $env:GITHUB_OUTPUT
    }
}

if ($env:GITHUB_EVENT_NAME -ne 'pull_request') {
    Out-Result $true "event $env:GITHUB_EVENT_NAME: everything runs"
    exit 0
}

$null = git rev-parse --verify --quiet 'HEAD^2' 2>$null
if ($LASTEXITCODE -ne 0) {
    Out-Result $true 'HEAD is not the merge of the request into its base'
    exit 0
}
# --no-renames: a renamed file is listed under both names, so a file tests read cannot hide behind a new name.
$files = @(git diff --no-renames --name-only HEAD^1 HEAD 2>$null)
if ($LASTEXITCODE -ne 0) {
    Out-Result $true 'the changed files cannot be listed'
    exit 0
}
if ($files.Count -eq 0) {
    Out-Result $true 'no changed file listed'
    exit 0
}
Write-Host "changed files:"
$files | ForEach-Object { Write-Host "  $_" }

# Where a file can be named: sources, tests, manifests, build scripts, scripts.
$scanned = @('crates', 'src', 'tests', 'examples', 'scripts', 'build.rs', 'Cargo.toml')
function Find-Mention([string] $needle) {
    $hits = @(git grep -i -l -F -e $needle -- @scanned 2>$null)
    # 0: a hit; 1: none. Anything else is a failed search, and a failed search cannot prove a file inert.
    if ($LASTEXITCODE -ne 0 -and $LASTEXITCODE -ne 1) {
        Out-Result $true "git grep failed (exit $LASTEXITCODE) while looking for $needle"
        exit 0
    }
    if ($hits.Count -gt 0) { return $hits[0] } else { return $null }
}

# Inert by place: documentation and licence files, never under specs/ or .github/. Not .gitattributes, which
# changes how every file is checked out, and not .gitignore.
$inertPath = '^(docs/.*|[^/]+\.md|LICENSE[^/]*|NOTICE)$'
$live = @()
foreach ($f in $files) {
    if ($f -notmatch $inertPath -or $f -match '^(specs|\.github)/') {
        $live += "$f (not a documentation file)"
        continue
    }
    # Inert by name: nothing scanned names the file. A literal path names it as a whole (with either separator);
    # a path built from pieces names its file or one of its folders as a quoted word.
    $parts = $f -split '/'
    $needles = @($f)
    if ($parts.Count -gt 1) { $needles += ($parts -join '\'); $needles += ($parts -join '\\') }
    foreach ($part in $parts) { $needles += "`"$part`""; $needles += "'$part'" }
    $named = $null
    foreach ($needle in $needles) {
        $named = Find-Mention $needle
        if ($named) { $live += "$f (`"$needle`" is in $named)"; break }
    }
}
if ($live.Count -gt 0) {
    Out-Result $true "changes that can affect the tests: $($live -join '; ')"
} else {
    Out-Result $false "only documentation files that nothing built or tested names: $($files -join ', ')"
}
# The last git grep may have exited 1 (no match); the step's exit code is this script's decision, not git's.
exit 0
