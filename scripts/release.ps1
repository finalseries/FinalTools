# Builds a FinalTools release on this machine: the release launcher, the installer, the checksum file and the signed
# update manifest. Publishes nothing unless -Publish is given; the owner runs that step (it needs the owner's `gh`
# login and the owner's 1Password for the signing key).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 [-SkipTests] [-SkipTagCheck] [-SkipSign] [-OutDir <folder>]
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Publish -Notes <release notes file>
#
# Steps, each stopping the script on failure:
#   1. the working tree is clean; the version is read from Cargo.toml ([package] version);
#   2. the tag v<version> points at HEAD, exists on finalseries/FinalTools, and the commit it names there (the peeled
#      tag) is HEAD. -SkipTagCheck skips this for a local dry run; it is refused together with -Publish;
#   3. `cargo build --release --offline --locked` (no network, the lockfile as committed); the executable is the one
#      cargo reports for the `finaltools` bin in that build (--message-format=json), wherever the target folder is;
#   4. unless -SkipTests: the launcher binary's own tests (src\gate.rs tripwires) and the pure crates' tests, offline;
#   5. the launcher's version resource reads back as <version>;
#   6. Inno Setup (ISCC.exe: $env:FINALTOOLS_ISCC, then its uninstall entry's InstallLocation under HKCU and HKLM,
#      then the default user and machine folders) compiles installer\FinalTools.iss into
#      <OutDir>\FinalTools-<version>-Setup.exe, with the brand icon decoded from assets\brand\app-icon.ico.b64;
#   7. <OutDir>\SHA256SUMS.txt (sha256sum format), and the installer's version resource reads back as <version>;
#   8. the update manifest <OutDir>\FinalTools-update.json (the owner's decisions 8, 9 and 18 of 2026-12-18): the
#      signing line `v1\n<version>\n<file>\n<size>\n<sha256>\n` signed with ECDSA P-256 over SHA-256, the signature
#      in the 64-byte r||s form `BCryptVerifySignature` takes. The private key is read from the owner's 1Password with
#      exactly one `op read` (each call asks the owner), imported into memory as a PKCS#8 blob, used, and cleared;
#      it is never written to disk or printed. Before signing, the public key it derives is compared with
#      `PUBLIC_KEY_HEX` in crates\ft-update-core\src\key.rs; the script stops on any difference. -SkipSign skips the
#      manifest for a local dry run; it is refused together with -Publish;
#   9. with -Publish: `gh release create v<version> <installer> <checksums> <manifest> -R finalseries/FinalTools
#      --verify-tag --title --notes-file`.
# Without -Publish the script prints that command and ends. Nothing here writes the clipboard.
[CmdletBinding()]
param(
  [switch]$Publish,
  [string]$Notes,
  [switch]$SkipTests,
  [switch]$SkipTagCheck,
  [switch]$SkipSign,
  [string]$OutDir = "target\installer"
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$Repo = 'finalseries/FinalTools'
# The private half of the release key, in the owner's 1Password (decision 18): PKCS#8 DER, base64, in a concealed
# field. The public half is in crates\ft-update-core\src\key.rs. Not a secret: a reference, readable only with the
# owner's 1Password unlocked.
$KeyRef = 'op://Private/FinalTools release signing key/private_key_pkcs8'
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

# The 1Password CLI: PATH first, then the WinGet package folder it installs into.
function Find-Op {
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
function Get-ManifestSignature([byte[]]$line, [string]$publicHex) {
  $op = Find-Op
  Write-Host "== op read (one call; approve it in 1Password)"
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
    $sig = $ecdsa.SignData($line)
    if ($sig.Length -ne 64) { throw "the signature is $($sig.Length) bytes, not the 64-byte r||s form" }
    if (-not $ecdsa.VerifyData($line, $sig)) { throw "the signature did not verify with its own key" }
    return $sig
  } finally {
    if ($pkcs8) { [Array]::Clear($pkcs8, 0, $pkcs8.Length) }
    if ($ecdsa) { $ecdsa.Dispose() }
    if ($key) { $key.Dispose() }
  }
}

# The manifest's text: the fields of crates\ft-update-core\src\manifest.rs, JSON, one line, UTF-8 without BOM.
function New-ManifestText([string]$version, [string]$file, [long]$size, [string]$sha256, [string]$sigBase64) {
  return '{"v":1,"version":"' + $version + '","file":"' + $file + '","size":' + $size + ',"sha256":"' + $sha256 + '","sig":"' + $sigBase64 + '"}'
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

# 1. Clean tree, version.
if ($Publish -and $SkipTagCheck) { throw "-SkipTagCheck cannot be combined with -Publish" }
if ($Publish -and $SkipSign) { throw "-SkipSign cannot be combined with -Publish" }
$dirty = git status --porcelain
if ($LASTEXITCODE -ne 0) { throw "git status failed" }
if ($dirty) { throw "the working tree is not clean:`n$($dirty -join "`n")" }
$version = Get-CargoVersion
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

# 3. The release launcher: the executable cargo reports for this very build.
Write-Host "== cargo build --release --offline --locked"
$messages = @(& cargo build --release --offline --locked --message-format=json-render-diagnostics)
if ($LASTEXITCODE -ne 0) { throw "cargo build failed (exit code $LASTEXITCODE)" }
$exe = $null
foreach ($m in $messages) {
  if (-not ("$m".StartsWith('{'))) { continue }
  $j = "$m" | ConvertFrom-Json
  if ($j.reason -eq 'compiler-artifact' -and $j.target.name -eq 'finaltools' -and @($j.target.kind) -contains 'bin' -and $j.executable) {
    $exe = $j.executable
  }
}
if (-not $exe -or -not (Test-Path $exe)) { throw "cargo reported no finaltools executable for this build" }
Write-Host "launcher: $exe"

# 4. Tests that need no desktop.
if (-not $SkipTests) {
  Invoke-Checked "launcher binary tests" { cargo test --offline --locked -p finaltools --bin finaltools }
  Invoke-Checked "pure crate tests" { cargo test --offline --locked -p ft-common -p ft-launcher-core -p ft-clip-core -p ft-actions-core -p ft-prefs-core -p ft-update-core }
}

# 5. The version inside the launcher.
Assert-VersionResource $exe $version

# 6. The installer.
$iscc = Find-Iscc
Write-Host "ISCC: $iscc"
$out = Join-Path $root $OutDir
New-Item -ItemType Directory -Force $out | Out-Null
$b64 = (Get-Content -Raw "$root\assets\brand\app-icon.ico.b64") -replace '\s', ''
$ico = Join-Path $out "app-icon.ico"
[IO.File]::WriteAllBytes($ico, [Convert]::FromBase64String($b64))
$setupName = "FinalTools-$version-Setup.exe"
$setup = Join-Path $out $setupName
if (Test-Path $setup) { Remove-Item $setup -Force }
Invoke-Checked "ISCC installer\FinalTools.iss" {
  & $iscc "/DAppVersion=$version" "/DExePath=$exe" "/DSetupIcon=$ico" "/O$out" /Qp "$root\installer\FinalTools.iss"
}
if (-not (Test-Path $setup)) { throw "ISCC produced no $setup" }

# 7. Checksums; the installer's own version.
Assert-VersionResource $setup $version
$hash = (Get-FileHash -Algorithm SHA256 $setup).Hash.ToLowerInvariant()
$sums = Join-Path $out "SHA256SUMS.txt"
[IO.File]::WriteAllText($sums, "$hash  $setupName`n", (New-Object System.Text.UTF8Encoding $false))
$size = (Get-Item $setup).Length
Write-Host ""
Write-Host "installer : $setup ($([math]::Round($size / 1MB, 2)) MB)"
Write-Host "sha256    : $hash"
Write-Host "checksums : $sums"

# 8. The signed update manifest. The signing line is exactly what crates\ft-update-core\src\manifest.rs hashes.
$manifest = Join-Path $out $ManifestName
if (Test-Path $manifest) { Remove-Item $manifest -Force }
$assets = @($setup, $sums)
if ($SkipSign) {
  Write-Host "manifest  : skipped (-SkipSign); the app cannot update to a release without it"
} else {
  $publicHex = Get-PublicKeyHex
  $utf8 = New-Object System.Text.UTF8Encoding $false
  $line = $utf8.GetBytes("v1`n$version`n$setupName`n$size`n$hash`n")
  $sig = Get-ManifestSignature $line $publicHex
  $text = New-ManifestText $version $setupName $size $hash ([Convert]::ToBase64String($sig))
  [IO.File]::WriteAllText($manifest, $text, $utf8)
  Write-Host "manifest  : $manifest"
  Write-Host "            $text"
  $assets += $manifest
}

# 9. Publishing, only when asked.
$quoted = ($assets | ForEach-Object { "`"$_`"" }) -join ' '
$command = "gh release create $tag $quoted -R $Repo --verify-tag --title `"FinalTools $version`" --notes-file `"<notes>`""
if ($Publish) {
  Invoke-Checked "gh release create $tag" {
    gh release create $tag @assets -R $Repo --verify-tag --title "FinalTools $version" --notes-file $Notes
  }
  Write-Host "published: https://github.com/$Repo/releases/tag/$tag"
} else {
  Write-Host ""
  if ($SkipTagCheck) {
    Write-Host "Not published (dry run). With $tag created, pushed and checked, the owner runs:"
  } else {
    Write-Host "Not published. The owner runs:"
  }
  Write-Host "  $command"
}
