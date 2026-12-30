# Builds a FinalTools release on this machine: the release launcher, the installer, the checksum file and the signed
# update manifest. Publishes nothing unless -Publish is given; the owner runs that step (it needs the owner's `gh`
# login and, for the signing key, the 1Password service account of this machine or the owner's own 1Password).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 [-SkipTests] [-SkipTagCheck] [-SkipSign] [-OutDir <folder>]
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Publish -Notes <release notes file>
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Review
#
# -Review only lists what the owner reads before a release: the changes since the previous release that a "release" rule
# of .github\cleanroom\redline-rust-desktop.txt covers. A normal run prints the same list before the publish command.
#
# Steps, each stopping the script on failure:
#   1. the working tree is clean; the version is read from Cargo.toml ([package] version);
#   2. the tag v<version> points at HEAD, exists on finalseries/FinalTools, and the commit it names there (the peeled
#      tag) is HEAD. -SkipTagCheck skips this for a local dry run; it is refused together with -Publish;
#   3. with -Publish: the latest push run of the `tests` workflow for HEAD on main (`gh run list --event push`) has
#      concluded `success`. The script stops, saying which it is, when that run cannot be read, when there is none,
#      when it has not finished, or when it ended with anything but success. No switch skips this; a run without
#      -Publish does not do it;
#   4. build the three binaries in release mode offline with the committed lockfile, the C runtime linked in, using Cargo's
#      reported artifacts;
#   5. unless -SkipTests: the launcher binary's own tests (src\gate.rs tripwires) and the pure crates' tests, offline;
#   6. the version resources, acceptance markers, no C runtime DLL needed, and the import tables of the two helpers (also
#      available via -CheckBinaries);
#   7. Inno Setup (ISCC.exe: $env:FINALTOOLS_ISCC, then its uninstall entry's InstallLocation under HKCU and HKLM,
#      then the default user and machine folders) compiles installer\FinalTools.iss into
#      <OutDir>\FinalTools-<version>-Setup.exe, with the brand icon decoded from assets\brand\app-icon.ico.b64;
#   8. <OutDir>\SHA256SUMS.txt (sha256sum format), and the installer's version resource reads back as <version>;
#   9. the update manifest <OutDir>\FinalTools-update.json (the owner's decisions 8, 9 and 18 of 2026-12-18): the
#      signing line `v1\n<version>\n<file>\n<size>\n<sha256>\n` signed with ECDSA P-256 over SHA-256, the signature
#      in the 64-byte r||s form `BCryptVerifySignature` takes. The private key is read from 1Password with exactly
#      one `op read` (by the service account where this machine has it, else by the owner, who is asked), imported
#      into memory as a PKCS#8 blob, used, and cleared; it is never written to disk or printed. Before signing, the public key it derives is compared with
#      `PUBLIC_KEY_HEX` in crates\ft-update-core\src\key.rs; the script stops on any difference. -SkipSign skips the
#      manifest for a local dry run; it is refused together with -Publish. Optional -MinimumVersion X.Y.Z signs
#      the v1 line plus "minimum_version=X.Y.Z\n" separately, keeping the v1 signature for older clients;
#  10. with -Publish: `gh release create v<version> <installer> <checksums> <manifest> -R finalseries/FinalTools
#      --verify-tag --title --notes-file`, then the website is built again so that it shows the new version.
# Without -Publish the script prints that command and ends. Nothing here writes the clipboard.
[CmdletBinding()]
param(
  [switch]$Publish,
  [string]$Notes,
  [switch]$SkipTests,
  [switch]$SkipTagCheck,
  [switch]$SkipSign,
  [string]$CheckBinaries,
  [switch]$Review,
  [string]$OutDir = "target\installer",
  [ValidatePattern('\A(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\z')]
  [string]$MinimumVersion
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$Repo = 'finalseries/FinalTools'
# The website reads the version and the download link from the latest release when it is built.
$SiteRepo = 'finalseries/finalseries.app'
# The private half of the release key, in the owner's 1Password (decision 18): PKCS#8 DER, base64, in a concealed
# field. The public half is in crates\ft-update-core\src\key.rs. Not a secret: a reference, by the ids of the vault for
# automation and the item, readable only by the read-only service account (the owner's, 2026-12-29) and the owner.
$KeyRef = 'op://3alez734txhi2vot2whbsz4bg4/e2fzjzflrzezudofhnrq66fv64/private_key_pkcs8'
$ManifestName = 'FinalTools-update.json'
$RemoteUrl = "https://github.com/$Repo.git"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Invoke-Checked([string]$what, [scriptblock]$run) {
  Write-Host "== $what"
  & $run
  if ($LASTEXITCODE -ne 0) { throw "$what failed (exit code $LASTEXITCODE)" }
}

function Get-CargoVersion {
  $inPackage = $false
  foreach ($line in Get-Content "$root\Cargo.toml") {
    if ($line -match '^\[(.+)\]\s*$') { $inPackage = ($Matches[1] -eq 'package'); continue }
    if ($inPackage -and $line -match '^version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"\s*$') { return $Matches[1] }
  }
  throw "Cargo.toml: no [package] version of the form MAJOR.MINOR.PATCH"
}

# The commit the tag names on the remote: the peeled line for an annotated tag, the tag line itself for a light one.
function Get-RemoteTagCommit([string]$tag) {
  $lines = @(git ls-remote --tags $RemoteUrl "refs/tags/$tag")
  if ($LASTEXITCODE -ne 0) { throw "git ls-remote $RemoteUrl failed" }
  $plain = $null; $peeled = $null
  foreach ($l in $lines) {
    $f = $l -split "\s+"
    if ($f.Count -lt 2) { continue }
    if ($f[1] -eq "refs/tags/$tag") { $plain = $f[0] }
    if ($f[1] -eq "refs/tags/$tag^{}") { $peeled = $f[0] }
  }
  if (-not $plain) { return $null }
  if ($peeled) { return $peeled } else { return $plain }
}

# The `tests` workflow run of `$commit` on main, the whole headless suite (tests.yml runs on every push to main; a tag
# starts none). Only runs of the `push` event count: a pull request from a fork's `main` would give its run the same head
# branch and commit. The script goes on only when the latest such run has concluded `success`; each other case is named,
# since each asks for something else: a `gh` that cannot read the runs, a commit that never ran on main, a run that
# is not finished yet, and a run that ended red.
function Assert-TestsPassedOnMain([string]$commit) {
  Write-Host "== tests on main for $commit"
  $lines = @(gh run list -R $Repo --workflow tests.yml --event push --branch main --commit $commit --limit 1 --json status,conclusion,url)
  if ($LASTEXITCODE -ne 0) { throw "the tests run of $commit on main could not be read: gh run list failed (exit code $LASTEXITCODE); nothing was published" }
  $runs = @(($lines -join "`n") | ConvertFrom-Json | ForEach-Object { $_ })
  if ($runs.Count -eq 0) { throw "no tests run of $commit on main was found; nothing was published. Is the commit on main, and has tests.yml run for it?" }
  $run = $runs[0]
  if ($run.status -ne 'completed') { throw "the tests run of $commit on main has not finished (status '$($run.status)'): $($run.url); nothing was published. Wait for it, then run again" }
  if ($run.conclusion -ne 'success') { throw "the tests run of $commit on main ended '$($run.conclusion)', not 'success': $($run.url); nothing was published" }
  Write-Host "tests on main for ${commit}: success ($($run.url))"
}

function Find-Iscc {
  $candidates = @()
  if ($env:FINALTOOLS_ISCC) { $candidates += $env:FINALTOOLS_ISCC }
  foreach ($hive in 'HKCU', 'HKLM') {
    foreach ($name in 'Inno Setup 7_is1', 'Inno Setup 6_is1') {
      $key = "${hive}:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$name"
      $wow = "${hive}:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\$name"
      foreach ($k in $key, $wow) {
        if (Test-Path $k) {
          $loc = (Get-ItemProperty $k -ErrorAction SilentlyContinue).InstallLocation
          if ($loc) { $candidates += (Join-Path $loc 'ISCC.exe') }
        }
      }
    }
  }
  foreach ($base in "$env:LOCALAPPDATA\Programs", $env:ProgramFiles, ${env:ProgramFiles(x86)}) {
    if ($base) { $candidates += "$base\Inno Setup 7\ISCC.exe"; $candidates += "$base\Inno Setup 6\ISCC.exe" }
  }
  foreach ($c in $candidates) { if ($c -and (Test-Path $c)) { return (Resolve-Path $c).Path } }
  throw "Inno Setup's ISCC.exe was not found. Install Inno Setup 7 (winget install --id JRSoftware.InnoSetup.7 --exact) or set FINALTOOLS_ISCC to its ISCC.exe."
}

# `PUBLIC_KEY_HEX` from key.rs: 128 hex digits, the X then the Y coordinate of the public key.
function Get-PublicKeyHex {
  $text = Get-Content -Raw "$root\crates\ft-update-core\src\key.rs"
  if ($text -notmatch 'PUBLIC_KEY_HEX:\s*&str\s*=\s*"([0-9a-f]{128})"') { throw "key.rs holds no PUBLIC_KEY_HEX of 128 hex digits: nothing can be signed" }
  return $Matches[1]
}

# The 1Password CLI: signed in as the read-only service account where this machine has it, which asks nobody; else the
# owner's, from PATH first, then the WinGet package folder it installs into.
function Find-Op {
  $agent = Join-Path $env:LOCALAPPDATA 'op-agent\op-agent.cmd'
  if (Test-Path $agent) { return $agent }
  $cmd = Get-Command op.exe -ErrorAction SilentlyContinue
  if ($cmd) { return $cmd.Source }
  $packages = Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Packages'
  if (Test-Path $packages) {
    $found = Get-ChildItem $packages -Directory -Filter 'AgileBits.1Password.CLI*' | ForEach-Object { Join-Path $_.FullName 'op.exe' } | Where-Object { Test-Path $_ } | Select-Object -First 1
    if ($found) { return $found }
  }
  throw "the 1Password CLI (op.exe) was not found on PATH or under $packages; install it (winget install --id AgileBits.1Password.CLI --exact) or run with -SkipSign for a dry run"
}

# Signs `$line` (bytes) with the key behind $KeyRef: one `op read`, the key in memory only, cleared after use. Returns
# the 64-byte r||s signature. Stops when the key does not derive $publicHex.
function Get-ManifestSignature([byte[]]$line, [string]$publicHex, [byte[]]$minimumLine) {
  $op = Find-Op
  Write-Host "== op read (one call, with $op; the owner's own 1Password asks for approval)"
  $b64 = & $op read $KeyRef
  if ($LASTEXITCODE -ne 0 -or -not $b64) { throw "op read failed (exit code $LASTEXITCODE); nothing was signed" }
  $pkcs8 = [Convert]::FromBase64String(($b64 -join '').Trim())
  $b64 = $null
  $key = $null
  $ecdsa = $null
  try {
    $key = [System.Security.Cryptography.CngKey]::Import($pkcs8, [System.Security.Cryptography.CngKeyBlobFormat]::Pkcs8PrivateBlob)
    [Array]::Clear($pkcs8, 0, $pkcs8.Length)
    # BCRYPT_ECCPUBLIC_BLOB: dwMagic, cbKey (4 bytes each), then X and Y, cbKey bytes each, big-endian.
    $blob = $key.Export([System.Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)
    $cb = [BitConverter]::ToUInt32($blob, 4)
    if ($cb -ne 32 -or $blob.Length -ne 8 + 2 * $cb) { throw "the key is not P-256 (cbKey $cb, blob $($blob.Length) bytes)" }
    $derived = ([BitConverter]::ToString($blob, 8, 64) -replace '-', '').ToLowerInvariant()
    if ($derived -ne $publicHex) { throw "the key behind $KeyRef derives public key $derived, but key.rs holds $publicHex; nothing was signed" }
    $ecdsa = New-Object System.Security.Cryptography.ECDsaCng($key)
    $ecdsa.HashAlgorithm = [System.Security.Cryptography.CngAlgorithm]::Sha256
    function Sign-Line([byte[]]$bytes) {
      $sig = $ecdsa.SignData($bytes)
      if ($sig.Length -ne 64) { throw "the signature is $($sig.Length) bytes, not the 64-byte r||s form" }
      if (-not $ecdsa.VerifyData($bytes, $sig)) { throw "the signature did not verify with its own key" }
      return [Convert]::ToBase64String($sig)
    }
    $signatures = @{ sig = Sign-Line $line }
    if ($minimumLine) { $signatures.minimum_sig = Sign-Line $minimumLine }
    return $signatures
  } finally {
    if ($pkcs8) { [Array]::Clear($pkcs8, 0, $pkcs8.Length) }
    if ($ecdsa) { $ecdsa.Dispose() }
    if ($key) { $key.Dispose() }
  }
}

# The manifest's text: the fields of crates\ft-update-core\src\manifest.rs, JSON, one line, UTF-8 without BOM.
function New-ManifestText([string]$version, [string]$file, [long]$size, [string]$sha256, [hashtable]$signatures, [string]$minimum) {
  $fields = [ordered]@{ v = 1; version = $version; file = $file; size = $size; sha256 = $sha256; sig = $signatures.sig }
  if ($minimum) {
    $fields.minimum_version = $minimum
    $fields.minimum_sig = $signatures.minimum_sig
  }
  return ($fields | ConvertTo-Json -Compress)
}

function Assert-VersionResource([string]$file, [string]$version) {
  # Inno Setup pads its version strings with spaces; the launcher's are exact.
  $info = (Get-Item $file).VersionInfo
  $fileVersion = "$($info.FileVersion)".Trim()
  $productVersion = "$($info.ProductVersion)".Trim()
  if ($productVersion -ne $version -or $fileVersion -ne $version) {
    throw "$file carries version '$fileVersion' / '$productVersion', expected '$version'"
  }
}

function Find-Dumpbin {
  $tool = Get-Command dumpbin.exe -ErrorAction SilentlyContinue
  if ($tool) { return $tool.Source }
  $vswhere = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) "Microsoft Visual Studio\Installer\vswhere.exe"
  if (Test-Path $vswhere) {
    $path = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -find 'VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe' | Select-Object -First 1
    if ($path -and (Test-Path -LiteralPath $path)) { return $path }
  }
  throw "dumpbin.exe not found. Run from the Visual Studio x64 developer shell."
}

function Assert-ReleaseBinaries([string]$launcher, [string[]]$helpers, [string]$version) {
  foreach ($file in @($launcher) + $helpers) {
    Assert-VersionResource $file $version
    $name = Split-Path -Leaf $file
    Write-Host "$name version $version"
    $bytes = [IO.File]::ReadAllBytes($file)
    if ([Text.Encoding]::ASCII.GetString($bytes).Contains('FT-SHOT-TEST-ACTIONS')) {
      throw "$name contains FT-SHOT-TEST-ACTIONS"
    }
    Write-Host "$name acceptance marker absent"
  }
  $dumpbin = Find-Dumpbin
  foreach ($file in @($launcher) + $helpers) {
    $name = Split-Path -Leaf $file
    $needs = @(& $dumpbin /nologo /dependents $file)
    if ($LASTEXITCODE -ne 0 -or -not ($needs -match '^\s*kernel32\.dll\s*$')) { throw "Cannot tell which DLLs $name needs" }
    $runtime = $needs -match '^\s*(vcruntime|msvcp|ucrtbase|api-ms-win-crt-)\S*\.dll\s*$'
    if ($runtime) { throw "$name needs the C runtime's DLLs: $(($runtime | ForEach-Object { $_.Trim() }) -join ', ')" }
    Write-Host "$name brings its own C runtime"
  }
  foreach ($file in $helpers) {
    $name = Split-Path -Leaf $file
    $imports = @(& $dumpbin /nologo /imports $file)
    if ($LASTEXITCODE -ne 0 -or -not ($imports -match '^\s*kernel32\.dll\s*$')) {
      throw "Cannot verify $name imports"
    }
    $forbidden = $imports -match '\b(SendInput|keybd_event|mouse_event|SetWindowsHookEx\w*|AttachThreadInput|LockSetForegroundWindow|AllowSetForegroundWindow|WinHttp\w*|WinInet\w*|WinSock\w*|ws2_32|wsock32|mswsock|ws2help|urlmon)\b'
    if ($forbidden) { throw "Forbidden $name imports: $($forbidden -join ', ')" }
    Write-Host "$name imports passed"
  }
}

# The changes since the previous release tag that a "release" rule covers. They merged without the owner's approval.
function Show-ReleaseReview {
  $previous = git describe --tags --abbrev=0 --match 'v[0-9]*' 'HEAD^'
  if ($LASTEXITCODE -ne 0 -or -not $previous) { throw "no earlier release tag before HEAD (git fetch --tags)" }
  $rules = @(Get-Content "$root\.github\cleanroom\redline-rust-desktop.txt" | Where-Object { $_ -match '^release\s+\S+\s+\S' })
  if (-not $rules) { throw "redline-rust-desktop.txt holds no release rule" }
  $encoding = [Console]::OutputEncoding
  [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
  try {
    $files = @(git -c core.quotepath=off diff --name-only --no-renames $previous HEAD)
    if ($LASTEXITCODE -ne 0) { throw "git diff $previous HEAD failed" }
    Write-Host ""
    Write-Host "== to review before this release: $previous to HEAD"
    $any = $false
    foreach ($rule in $rules) {
      $null, $name, $regex = $rule.Trim() -split '\s+', 3
      $hit = @($files | Where-Object { $_ -match $regex })
      if (-not $hit) { continue }
      $any = $true
      Write-Host ""
      Write-Host "[$name]"
      foreach ($f in $hit) { Write-Host "  $f" }
      $commits = @(git log --format='%h %s' "$previous..HEAD" -- $hit)
      if ($LASTEXITCODE -ne 0) { throw "git log failed" }
      foreach ($c in $commits) { Write-Host "    $c" }
    }
    if (-not $any) { Write-Host "nothing" }
    Write-Host ""
  } finally {
    [Console]::OutputEncoding = $encoding
  }
}

if ($Review) {
  Show-ReleaseReview
  return
}

if ($PSBoundParameters.ContainsKey('CheckBinaries')) {
  if ($Publish) { throw "-CheckBinaries cannot be combined with -Publish" }
  $folder = (Resolve-Path -LiteralPath $CheckBinaries).Path
  Assert-ReleaseBinaries "$folder\finaltools.exe" @("$folder\ft-screenshot.exe", "$folder\ft-files.exe") (Get-CargoVersion)
  return
}

# 1. Clean tree, version.
if ($Publish -and $SkipTagCheck) { throw "-SkipTagCheck cannot be combined with -Publish" }
if ($Publish -and $SkipSign) { throw "-SkipSign cannot be combined with -Publish" }
$dirty = git status --porcelain
if ($LASTEXITCODE -ne 0) { throw "git status failed" }
if ($dirty) { throw "the working tree is not clean:`n$($dirty -join "`n")" }
$version = Get-CargoVersion
if ($MinimumVersion -and ([version]$MinimumVersion -gt [version]$version)) {
  throw "-MinimumVersion cannot exceed $version"
}
$tag = "v$version"
$head = git rev-parse HEAD
Write-Host "FinalTools $version ($tag), HEAD $head"

# 2. The tag: local, on the remote, and the same commit.
if ($Publish) {
  if (-not $Notes) { throw "-Publish needs -Notes <release notes file>" }
  if (-not (Test-Path $Notes)) { throw "release notes file not found: $Notes" }
}
if ($SkipTagCheck) {
  Write-Host "tag check skipped (-SkipTagCheck): a dry run, nothing can be published from it"
} else {
  $pointing = @(git tag --points-at HEAD)
  if ($pointing -notcontains $tag) {
    throw "tag $tag does not point at HEAD. Create and push it first:`n  git tag -a $tag -m 'FinalTools $version'`n  git push origin $tag"
  }
  $remote = Get-RemoteTagCommit $tag
  if (-not $remote) { throw "tag $tag is not on $Repo yet. Push it first:`n  git push origin $tag" }
  if ($remote -ne $head) { throw "tag $tag on $Repo names commit $remote, but HEAD is $head" }
  Write-Host "tag $tag on $Repo names HEAD"
}

# 3. With -Publish: the commit's tests on main are green. Checked before anything is built, so that a red or unfinished
# run costs no build; a run without -Publish publishes nothing and is not held up by it.
if ($Publish) { Assert-TestsPassedOnMain $head }

# 4. Keep the launcher's Windows features out of the helpers' builds. Use only the
# executable reported by Cargo for each invocation, even with a custom target directory.
function Build-ReleaseBinary([string]$name) {
  Write-Host "== cargo build --release --offline --locked -p $name --bin $name"
  # The C runtime goes into the program: a new Windows has no VCRUNTIME140.dll, and the installer brings none.
  # Cargo takes CARGO_ENCODED_RUSTFLAGS (parted by 0x1F) before RUSTFLAGS, so what either holds is carried over in it.
  $encoded = $env:CARGO_ENCODED_RUSTFLAGS
  $flags = @(if ($encoded) { $encoded -split [char]0x1F } else { "$env:RUSTFLAGS" -split ' ' | Where-Object { $_ } })
  $env:CARGO_ENCODED_RUSTFLAGS = ($flags + '-C' + 'target-feature=+crt-static') -join [char]0x1F
  try {
    $messages = @(& cargo build --release --offline --locked -p $name --bin $name --message-format=json-render-diagnostics)
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed (exit code $LASTEXITCODE)" }
  } finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $encoded
  }
  foreach ($m in $messages) {
    if (-not ("$m".StartsWith('{'))) { continue }
    $j = "$m" | ConvertFrom-Json
    if ($j.reason -eq 'compiler-artifact' -and $j.target.name -eq $name -and @($j.target.kind) -contains 'bin' -and $j.executable -and (Test-Path -LiteralPath $j.executable)) {
      return $j.executable
    }
  }
  throw "cargo reported no $name executable for this build"
}
$exe = Build-ReleaseBinary 'finaltools'
$shot = Build-ReleaseBinary 'ft-screenshot'
$files = Build-ReleaseBinary 'ft-files'
Write-Host "launcher: $exe"
Write-Host "helpers: $shot, $files"

# 5. Tests that need no desktop.
if (-not $SkipTests) {
  Invoke-Checked "launcher binary tests" { cargo test --offline --locked -p finaltools --bin finaltools }
  Invoke-Checked "screenshot tests" { cargo test --offline --locked -p ft-shot-core -p ft-screenshot }
  Invoke-Checked "file search tests" { cargo test --offline --locked -p ft-files-core -p ft-files }
  Invoke-Checked "pure crate tests" { cargo test --offline --locked -p ft-common -p ft-launcher-core -p ft-shots-core -p ft-clip-core -p ft-actions-core -p ft-prefs-core -p ft-update-core -p ft-plugin-core -p ft-plugin-store }
}

# 6. Check the exact files handed to the installer.
Assert-ReleaseBinaries $exe @($shot, $files) $version

# 7. The installer.
$iscc = Find-Iscc
Write-Host "ISCC: $iscc"
$out = Join-Path $root $OutDir
New-Item -ItemType Directory -Force $out | Out-Null
# A brand picture, committed as base64 text, as the file ISCC reads.
function Expand-Brand([string]$name) {
  $file = Join-Path $out $name
  $b64 = (Get-Content -Raw "$root\assets\brand\$name.b64") -replace '\s', ''
  [IO.File]::WriteAllBytes($file, [Convert]::FromBase64String($b64))
  return $file
}
$ico = Expand-Brand "app-icon.ico"
$side = "$(Expand-Brand 'setup-side-202.png'),$(Expand-Brand 'setup-side-403.png')"
$corner = "$(Expand-Brand 'setup-corner-58.png'),$(Expand-Brand 'setup-corner-124.png')"
$setupName = "FinalTools-$version-Setup.exe"
$setup = Join-Path $out $setupName
if (Test-Path $setup) { Remove-Item $setup -Force }
Invoke-Checked "ISCC installer\FinalTools.iss" {
  & $iscc "/DAppVersion=$version" "/DExePath=$exe" "/DShotPath=$shot" "/DFilesPath=$files" "/DSetupIcon=$ico" "/DSideImages=$side" "/DCornerImages=$corner" "/O$out" /Qp "$root\installer\FinalTools.iss"
}
if (-not (Test-Path $setup)) { throw "ISCC produced no $setup" }

# 8. Checksums; the installer's own version.
Assert-VersionResource $setup $version
$hash = (Get-FileHash -Algorithm SHA256 $setup).Hash.ToLowerInvariant()
$sums = Join-Path $out "SHA256SUMS.txt"
[IO.File]::WriteAllText($sums, "$hash  $setupName`n", (New-Object System.Text.UTF8Encoding $false))
$size = (Get-Item $setup).Length
Write-Host ""
Write-Host "installer : $setup ($([math]::Round($size / 1MB, 2)) MB)"
Write-Host "sha256    : $hash"
Write-Host "checksums : $sums"

# 9. The signed update manifest. The signing line is exactly what crates\ft-update-core\src\manifest.rs hashes.
$manifest = Join-Path $out $ManifestName
if (Test-Path $manifest) { Remove-Item $manifest -Force }
$assets = @($setup, $sums)
if ($SkipSign) {
  Write-Host "manifest  : skipped (-SkipSign); the app cannot update to a release without it"
} else {
  $publicHex = Get-PublicKeyHex
  $utf8 = New-Object System.Text.UTF8Encoding $false
  $line = "v1`n$version`n$setupName`n$size`n$hash`n"
  $minimumLine = $null
  if ($MinimumVersion) { $minimumLine = $utf8.GetBytes("${line}minimum_version=$MinimumVersion`n") }
  $signatures = Get-ManifestSignature $utf8.GetBytes($line) $publicHex $minimumLine
  $text = New-ManifestText $version $setupName $size $hash $signatures $MinimumVersion
  [IO.File]::WriteAllText($manifest, $text, $utf8)
  Write-Host "manifest  : $manifest"
  Write-Host "            $text"
  $assets += $manifest
}

# 10. Publishing, only when asked.
Show-ReleaseReview
$quoted = ($assets | ForEach-Object { "`"$_`"" }) -join ' '
$command = "gh release create $tag $quoted -R $Repo --verify-tag --title `"FinalTools $version`" --notes-file `"<notes>`""
if ($Publish) {
  Invoke-Checked "gh release create $tag" {
    gh release create $tag @assets -R $Repo --verify-tag --title "FinalTools $version" --notes-file $Notes
  }
  Write-Host "published: https://github.com/$Repo/releases/tag/$tag"
  # The release is out by now, so a failure here is told and does not fail the script.
  gh workflow run deploy.yml -R $SiteRepo
  if ($LASTEXITCODE -eq 0) {
    Write-Host "website   : rebuilding https://finalseries.app"
  } else {
    Write-Warning "The website still shows the previous version. Run: gh workflow run deploy.yml -R $SiteRepo"
  }
} else {
  Write-Host ""
  if ($SkipTagCheck) {
    Write-Host "Not published (dry run). With $tag created, pushed and checked, the owner runs:"
  } else {
    Write-Host "Not published. The owner runs:"
  }
  Write-Host "  $command"
}
