# Reuse Cargo dependencies across trusted worktrees of one clone.
# Usage: .\scripts\cargo-local.ps1 test ft-screenshot ft-shot-core
#        .\scripts\cargo-local.ps1 check ft-ui
#        .\scripts\cargo-local.ps1 -Quiet test ft-actions-core
# Use ordinary Cargo for custom flags, profiles or untrusted branches.
param(
    [Parameter(Mandatory, Position=0)][ValidateSet('test', 'check', 'clippy')][string] $Command,
    [Parameter(Mandatory, Position=1, ValueFromRemainingArguments)][string[]] $Package,
    [switch] $Quiet
)
$ErrorActionPreference = 'Stop'
$Command = $Command.ToLowerInvariant()
$packages = foreach ($name in $Package) {
    if ($name -notmatch '^[a-zA-Z0-9_][a-zA-Z0-9_-]*$') { throw "Expected a package name, got '$name'" }
    '-p'
    $name
}

$options = @('--locked')
if ($Quiet) { $options += '--quiet' }

Push-Location (Split-Path $PSScriptRoot)
$previousBuild = $env:CARGO_BUILD_BUILD_DIR
$lease = $null
try {
    $common = git rev-parse --path-format=absolute --git-common-dir
    if ($LASTEXITCODE -or !$common) { throw 'Cannot locate shared Git directory' }
    $private = git rev-parse --absolute-git-dir
    if ($LASTEXITCODE -or !$private) { throw 'Cannot locate worktree Git directory' }

    # Keep one cache per clone. Never spend a build waiting for another agent.
    $cache = Join-Path $common 'ft-local-cache-v1'
    [void][IO.Directory]::CreateDirectory($cache)
    try {
        $lease = [IO.File]::Open((Join-Path $cache 'lease'), 'OpenOrCreate', 'ReadWrite', 'None')
    } catch [IO.IOException] {
        Write-Host 'Shared cache unavailable. Using ordinary Cargo.'
        cargo $Command @options @packages
        exit $LASTEXITCODE
    }

    # Keep intermediate artifacts here too, including when Cargo has a separate build-dir.
    $target = Join-Path $cache 'target'
    $env:CARGO_BUILD_BUILD_DIR = $target
    $options += @('--target-dir', $target)
    $stamp = Join-Path $private 'ft-local-cache-id'
    $owner = Join-Path $cache 'owner'
    if (!(Test-Path -LiteralPath $stamp)) {
        [IO.File]::WriteAllText($stamp, [Guid]::NewGuid().ToString())
    }
    $id = [IO.File]::ReadAllText($stamp)
    if (!$id -or ![IO.File]::Exists($owner) -or [IO.File]::ReadAllText($owner) -ne $id) {
        # Timestamps alone cannot distinguish different checkouts. Rebuild local
        # crates, including build scripts and embedded absolute paths, on handoff.
        if (Test-Path -LiteralPath $target) {
            $json = cargo metadata --format-version 1 --no-deps --locked
            if ($LASTEXITCODE) { exit $LASTEXITCODE }
            $workspace = ($json | ConvertFrom-Json).packages
            if (!$workspace.Count) { throw 'No workspace packages found' }
            $clean = foreach ($member in $workspace) { '-p'; $member.name }
            cargo clean @options @clean
            if ($LASTEXITCODE) { exit $LASTEXITCODE }
        }
        [IO.File]::WriteAllText($owner, $id)
    }
    cargo $Command @options @packages
    exit $LASTEXITCODE
} finally {
    if ($lease) { $lease.Dispose() }
    $env:CARGO_BUILD_BUILD_DIR = $previousBuild
    Pop-Location
}
