# The installer and the release (PR A)

Implementation notes for `installer/FinalTools.iss`, `scripts/release.ps1` and the version resource in `build.rs`.
The owner's decisions of 2026-12-18 (recorded outside the repository): a per-user installer built with Inno Setup 7,
first version `0.1.0`, the owner alone publishes. `specs/` is unchanged by this work.

## What is where

| Piece | Where | Notes |
|---|---|---|
| Version | `Cargo.toml` `[package] version` | The one source. `build.rs` writes it into the launcher's `VS_VERSIONINFO` resource (file and product version `a.b.c.0`, strings in a zh-CN Unicode table); 关于 shows `CARGO_PKG_VERSION`; the release script passes it to the installer as `/DAppVersion` and names the files after it. |
| Installer script | `installer/FinalTools.iss` | Inno Setup 7; `PrivilegesRequired=lowest`, `{userpf}\FinalTools` = `%LOCALAPPDATA%\Programs\FinalTools`, x64 Setup, Simplified Chinese (the official `ChineseSimplified.isl` bundled with Inno Setup), Start-menu shortcut, uninstall entry under HKCU. |
| Release steps | `scripts/release.ps1` | Clean tree, offline locked release build, the non-desktop tests, the version read back from both executables, ISCC, `SHA256SUMS.txt`. Publishes only with `-Publish -Notes <file>`, which the owner runs. |
| Program folder | `%LOCALAPPDATA%\Programs\FinalTools` | `finaltools.exe`, the two licence files, `unins000.exe`/`.dat`. |
| User data | `%LOCALAPPDATA%\FinalTools\launcher` | Unchanged: `storage::default_data_dir` does not depend on where the exe is, so an installed copy and an earlier loose copy share it. |

## Behaviour the script rests on (Inno Setup help, opened 2026-12-18)

- `PrivilegesRequired=lowest`: "Setup will not request to be run with administrative privileges ... and will always run
  in non administrative install mode"; `{userpf}` is "the same directory as `{localappdata}\Programs`".
- A running FinalTools: `[Code]` posts `WM_CLOSE` to every `FinalTools.Launcher` window at `ssInstall` (the
  launcher's one close path, REQ-407, so its data is written) and waits for the process; `CloseApplications=yes`
  stays as the net ("Setup uses Windows Restart Manager to detect, close, and restart applications"). Restart
  Manager alone would end the launcher by force after 30 s ("An application that does not respond to a shutdown
  request is forced to shut down within 30 seconds", RmShutdown), since the launcher answers `WM_ENDSESSION` by
  flushing, not by exiting. `RestartApplications=no`: the restart is the `[Run]` entry (`postinstall nowait`, no
  `skipifsilent`), so the new version starts after a silent update too; the wizard shows it as a checked box.
- The startup entry (04's REQ-410) is never written by the installer. On uninstall the Run value `FinalTools` is
  deleted only when its command's executable is `{app}\finaltools.exe` (the same reading as `startup::exe_of`);
  an entry that starts another copy is kept and 04's page keeps saying 开机启动的是另一个位置的 FinalTools。
- User data on uninstall: the wizard asks (default 否, keep); a silent uninstall keeps unless `/DELETEDATA=1`.
- Silent runs: `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /LOG=<file>` on both Setup and the uninstaller.

## Tests

- `tests/version_resource.rs`: the launcher cargo built is read with `FileVersionInfo` (PowerShell, i.e.
  `GetFileVersionInfo`): versions, parts and strings.
- `tests/installer.rs`: ISCC compiles the script with `/DTEST` (AppId `FinalToolsTest`, `CreateUninstallRegKey=no`,
  no `[Icons]`, no `[Run]`, a window class nothing uses, the Run key `HKCU\Software\FinalTools\TestRun`, the data
  folder beside the install folder); installs into `%TEMP%\ft-installer-test-<pid>\app`, checks the files and that no
  uninstall entry exists, then uninstalls twice: a foreign Run value and the data folder are kept; the own Run value is
  removed and `/DELETEDATA=1` removes the data folder. The test cleans the folder and the test key up. It needs Inno
  Setup on the machine and fails with a message when it is absent.
- The gate (`src/gate.rs`) scans `Cargo.toml`, `build.rs`, `crates`, `src` and `tests`; `installer/` and `scripts/`
  are outside it, and the new tests name no registry function and no Run key path.

## By hand (what no test can do)

1. Run the real installer: SmartScreen shows its warning for an unsigned, not yet known file (更多信息 → 仍要运行);
   compare the SHA-256 with `SHA256SUMS.txt`.
2. The wizard is in Simplified Chinese; the program lands in `%LOCALAPPDATA%\Programs\FinalTools`; the Start menu
   has FinalTools; 关于 shows the version; Explorer's Details tab on `finaltools.exe` shows it.
3. Install over a running FinalTools: it closes before the files are replaced and starts again at the end.
4. 开机启动 on, sign out and in: the installed copy starts.
5. Uninstall: asked about the data, 否 keeps `%LOCALAPPDATA%\FinalTools`; the Run value is gone when it pointed at
   the installed copy.
6. `scripts/release.ps1` without `-Publish` ends with the `gh` command printed and nothing published.
