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

$files = @(git diff --name-only HEAD^1 HEAD 2>$null)
if ($LASTEXITCODE -ne 0) {
    Out-Result $true "the changed files cannot be listed: $files"
    exit 0
}
if ($files.Count -eq 0) {
    Out-Result $true 'no changed file listed'
    exit 0
}
Write-Host "changed files:"
$files | ForEach-Object { Write-Host "  $_" }

# Inert by place: documentation and licence files, never under specs/ or .github/.
$inertPath = '^(docs/.*|[^/]+\.md|LICENSE[^/]*|NOTICE|\.gitignore|\.gitattributes)$'
$live = @()
foreach ($f in $files) {
    if ($f -notmatch $inertPath -or $f -match '^(specs|\.github)/') {
        $live += "$f (not a documentation file)"
        continue
    }
    # Inert by name: nothing that is built or tested mentions the file's name.
    $name = [System.IO.Path]::GetFileName($f)
    $mentions = @(git grep -i -l -F -e $name -- crates src tests examples scripts build.rs Cargo.toml 2>$null)
    if ($mentions.Count -gt 0) {
        $live += "$f (named in $($mentions[0]))"
    }
}
if ($live.Count -gt 0) {
    Out-Result $true "changes that can affect the tests: $($live -join '; ')"
} else {
    Out-Result $false "only documentation files that nothing built or tested names: $($files -join ', ')"
}
