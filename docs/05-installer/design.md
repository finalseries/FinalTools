# The installer and the release (PR A)

Implementation notes for `installer/FinalTools.iss`, `scripts/release.ps1` and the version resource in `build.rs`.
The owner's decisions of 2026-12-18 (recorded outside the repository): a per-user installer built with Inno Setup 7,
first version `0.1.0`, the owner alone publishes. `specs/` is unchanged by this work.

## What is where

| Piece | Where | Notes |
|---|---|---|
| Version | `Cargo.toml` `[package] version` | The one source. `build.rs` writes it into the launcher's `VS_VERSIONINFO` resource (file and product version `a.b.c.0`, strings in a zh-CN Unicode table, `FileDescription` "FinalTools": the name in Windows' list of tray icons and in Task Manager. 02 does not take it as the source of a copy, because there it marks the launcher's own writes, so an ordinary copy made from the launcher's window goes by the file name); 关于 shows `CARGO_PKG_VERSION`; the release script passes it to the installer as `/DAppVersion` and names the files after it. |
| Installer script | `installer/FinalTools.iss` | Inno Setup 7; `PrivilegesRequired=lowest`, `{userpf}\FinalTools` = `%LOCALAPPDATA%\Programs\FinalTools`, x64 Setup, English and Simplified Chinese (`Default.isl` and the official `ChineseSimplified.isl`, both bundled with Inno Setup; see The language below), Start-menu shortcut, uninstall entry under HKCU. |
| Release steps | `scripts/release.ps1` | Clean tree; the tag `v<version>` points at HEAD and names HEAD on `finalseries/FinalTools` too (`git ls-remote`, the peeled tag; `-SkipTagCheck` for a local dry run, refused with `-Publish`); offline locked release build, the executable taken from cargo's own artifact report (`--message-format=json`), so another target folder cannot hand over a stale file; the C runtime is linked in (`+crt-static`, set by the script for these three builds) and the script stops if any of them still needs `VCRUNTIME140.dll` or its like, which a new Windows does not have and the installer does not bring; the non-desktop tests; the version read back from all three executables; `ft-screenshot.exe` and `ft-files.exe` import nothing that sends input or reaches a network; ISCC; `SHA256SUMS.txt`. Publishes only with `-Publish -Notes <file>`, which the owner runs; the `gh` command names `-R finalseries/FinalTools`. |
| Program folder | `%LOCALAPPDATA%\Programs\FinalTools` | `finaltools.exe`, `ft-screenshot.exe`, `ft-files.exe` (14-files), `LICENSE-APACHE`, `NOTICE`, `unins000.exe`/`.dat`. |
| User data | `%LOCALAPPDATA%\FinalTools\launcher` | Unchanged: `storage::default_data_dir` does not depend on where the exe is, so an installed copy and an earlier loose copy share it. |

## What a person sees (2026-12-23)

The owner's request: the installer in the program's own liquid glass, the plug-ins to choose, and a step for the hotkeys
and Windows' screenshot program that shows how each stands and forces nothing.

| Step | On it |
|---|---|
| 欢迎 | 简体中文 or English, by the heading. 音量, 显示器亮度, LocalSend 互传 and TinyImg, on at the first install, and AI 生图, off. A plug-in that is there already is shown and not offered; at a later install nothing is on that the person left out or removed since |
| 安装 | How far it is; nothing ends the window meanwhile. A failure says why, with 重试 |
| 搜索文件 | At a first install only (14's REQ-1408): what of the files is searched and in which memory tier, with what suits this computer chosen, what each means, the memory it takes and that it can be changed later. 文件预览 is under it, on unless nothing is searched (`docs/14-files/design.md`, section 12). 下一步 without a change takes the recommended ones; the window closed here has chosen nothing, and FinalTools asks at its next start |
| 快捷键与截图 | The summon and the capture's combination, each with a few others to change to; whether each is free (taken for a moment with `RegisterHotKey` and given back) and whether FinalTools is Windows' screenshot program, looked at again every second. 抢回 is offered while another program holds the summon. Alt+Shift+S, which the system holds while another program is its screenshot program, says that choosing FinalTools below frees it (`snip::frees`; the settings pages say it too). A combination something else of FinalTools has, the clipboard history's among them, is not offered, since FinalTools is closed and it would look free; one chosen for both is said to be the same and not written |
| 完成 | The combination FinalTools will have, 打开 FinalTools. It comes once the choices are written; if they cannot be, the step before says why, with 重试 and 跳过 |

How it works:

1. Setup, started by a person, unpacks `finaltools.exe` into its temporary folder and runs it with `--setup-ui <file>`
   (`InitializeSetup`; `ft-launcher-win`, `app/setup_ui.rs`, which describes the file). It waits for its end and then
   ends too, with Inno Setup's exit code 1, since its own wizard never ran. Programs that install FinalTools read an
   exit code from silent runs, where nothing of this happens. Between the two a small window says 正在准备: Windows' virus
   scan holds a program it does not know for some seconds (3 to 4 on the owner's machine, 2026-12-23), and the glass
   window hides it as it comes up.
2. That window runs the same Setup again with `/VERYSILENT`, the path every update takes and `tests/installer.rs` runs,
   with `/PLUGINS=` for what was chosen and `/TOLD=<file>` for a file Setup appends to: `percent`, `closed`, `failed`,
   `app`. The log is `%TEMP%\FinalTools-Setup.log`.
3. 搜索文件 comes after the files, because `ft-files.exe look` says what the computer has: its memory, its drives and about how many
   files. That is asked on a thread of its own and takes less than a second; until it is there, or if a drive that sleeps keeps it
   for 3 seconds, the step can be used all the same, without the numbers and with 快 chosen. What is shown as the person goes on is what is written. An update never asks, by hand or not:
   FinalTools itself does (REQ-1409), once. The hotkeys come after the files too: a FinalTools that ran is closed by then and no longer holds them.
4. What was chosen is written to `<data>\launcher\setup-choices.txt`; FinalTools takes it over at its next start
   (`app/setup.rs`), the hotkeys before the first registration, the plug-ins through the store. `files\t<range>\t<tier>` is taken
   only while nothing was chosen in FinalTools itself; a silent run writes none and keeps one that waits. A hotkey goes from the
   file once its setting is on disk, a plug-in once it is there. What waits there from an earlier install is chosen
   again at the next one; hotkeys that could not be read stay as they are, but for those the person chooses anew.
   快速设置 has the same things later (`docs/04-preferences`, section 15).
   A first install also writes `pins`: that start pins 音量, 显示器亮度 and LocalSend 互传, in this order, chosen or not
   (the owner's request of 2026-12-26). It is dropped without effect where the person's own data is there already, and an
   update never writes it. Someone who had FinalTools before is offered the same pins once by the program itself (`docs/08-plugins/panel.md`, section 5).
5. 打开 FinalTools starts it. If Windows refuses, the last step stays and says why, with 重试.

The colours are the system's mode, or the person's own at an update. Inno Setup's own pages have the same steps and are
shown instead, always dark, when the window cannot be drawn, while a screen reader runs (GPUI's controls are not named
to one here) and with `/CLASSIC=1`. What their page 搜索文件 shows comes from the installed program (`--setup-files <file> <language>`), so
the names, the recommendation and the numbers are the same everywhere (REQ-1433). A silent first install chooses the four that are on, one after an earlier install only what of its choice still waits, a
silent update leaves the choices alone, and
`/PLUGINS=<id>,<id>` or `/PLUGINS=` says otherwise in either: it replaces the plug-ins of the file, but for 文件预览, which goes with the file search, and leaves its hotkeys.
A silent run whose choices cannot be written ends with exit code 10 and says `failed` before `app` in `/TOLD=`: the files
are in place, the choices are not. The glass window goes on from there, since it writes them itself.
In an install a person sees, `/PLUGINS=` says which are checked at first, and `/NOSTART=1` leaves 打开 FinalTools out.

## The language (04's REQ-442, 2026-12-27)

- **Which one.** `Language` in `[Code]` and `language` in `app/setup_ui.rs` have one rule: a choice in
  `setup-choices.txt` that FinalTools has not taken over yet, else 界面语言 in `preferences.json`, else Chinese where
  a version before 0.12 ran, which had nothing else (section 17 of `docs/04-preferences/design.md`), else Chinese on a
  Windows shown in Chinese of either script and English on any other. Inno Setup's own detection does not do: it knows
  neither the settings nor that a Windows in Traditional Chinese gets the Simplified texts ("Simplified Chinese is
  excluded from consideration in this step if the user's UI language or locale ... is Traditional Chinese").
- **The glass window** changes at once, in place. A language other than the one it came up in is written as
  `language\t<zh-CN|en>` with the other choices; coming back to that one writes none, so 跟随系统 stays. FinalTools takes it over
  before its first text (`setup::take_settings`). The silent Setup inside gets it as `/LANG=`, for its messages in `/TOLD=`.
- **What it will be** stands on the first page of either window, in Chinese and in English, so whoever reads only one of
  them learns it: the language FinalTools will have, and that it is the one of Windows where the setting stays 跟随系统.
- **A silent run** writes no language and keeps one that waits. The Chinese of a version before 0.12 is kept by FinalTools
  itself at its next start, whichever way it was updated.
- **The wizard** has the choice in the line of its buttons, on the first page. Inno Setup reads its own texts once, so
  choosing the other language starts the wizard anew in it, with the plug-ins as they were checked. It
  is started anew in the same way where Setup came up in another language than the rule says. The new one gets the
  language the first came up in as `/SHOWN=`: as in the glass window, only another one is written. The one it replaces waits out
  of sight and ends with its exit code. The start goes through `CreateProcess`: the script's `Exec` refuses to start the
  Setup it is called from. With `/LOG=x.log` the new one writes `x-2.log`, or the next number no file has, because the first still
  has its own open.
- **The uninstaller** keeps the texts of the language FinalTools was installed in. Where the one set since is another, it
  asks its first question with the script's own texts and then runs itself once more with `/SILENT /ASKED=1`: Inno Setup asks
  nothing then, and what is still to be asked and said comes from the script, in that language. The second run takes the
  place of the first: it is started from the same copy in the temporary folder, with the first part of the uninstaller
  (`unins000.exe`) as its own, and the one it replaces lets go of `unins000.dat`, waits, and ends with its exit code. So
  whoever waits for `unins000.exe` sees what they would without it.
- `Said` reads a text that is there in both languages, `<Name>_en` and `<Name>_zh_cn`, for all that is said where Setup's own
  language can be another one.

## Behaviour the script rests on (Inno Setup help, opened 2026-12-18)

- `PrivilegesRequired=lowest`: "Setup will not request to be run with administrative privileges ... and will always run
  in non administrative install mode"; `{userpf}` is "the same directory as `{localappdata}\Programs`".
- A running FinalTools: `[Code]` posts `WM_CLOSE` to every `FinalTools.Launcher` window at `ssInstall` (the
  launcher's one close path, REQ-407, so its data is written) and waits for the process; `CloseApplications=yes`
  stays as the net ("Setup uses Windows Restart Manager to detect, close, and restart applications"). Restart
  Manager alone would end the launcher by force after 30 s ("An application that does not respond to a shutdown
  request is forced to shut down within 30 seconds", RmShutdown), since the launcher answers `WM_ENDSESSION` by
  flushing, not by exiting. `RestartApplications=no`: the restart is the `[Run]` entry (`postinstall nowait`, no
  `skipifsilent`), so the new version starts after a silent update too; the wizard shows it as a checked box. The glass window passes `/NOSTART=1` and starts it itself.
- `RedirectionGuard=no` (2026-12-28). Inno Setup 7 turns this Windows protection on by default, and its help says that child
  processes inherit it, with `PrivilegesRequired=lowest` those of `[Run]` too. FinalTools started by its installer, so after every
  update, could then not go through a junction the person made, nor could anything it starts: seen as `WinError 448` from a
  plug-in's yt-dlp, at a folder of Scoop's in `PATH`, until the next sign-in. The protection is for a Setup that runs elevated and
  could be led to write elsewhere; this one never does. An update that a FinalTools with the protection starts still has it from
  there, so the first one with this setting ends it only at the next sign-in.
- The startup entry (04's REQ-410) is never written by the installer. On uninstall the Run value `FinalTools` is
  deleted only when its command's executable is `{app}\finaltools.exe` (the same reading as `startup::exe_of`);
  an entry that starts another copy is kept and 04's page keeps saying 开机启动的是另一个位置的 FinalTools。
  With the entry goes the file `startup-set` in the data folder, so FinalTools switches it on again at its next first
  start; FinalTools itself writes the entry, on by default (04's section 5.1).
- A FinalTools that does not close within 10 s stops Setup (at `ssInstall`, before any file is replaced) and the
  uninstaller (at `usUninstall`) with 「FinalTools 仍在运行，无法继续」: `Abort` from those two events ends them (the
  Abort help topic); the message is suppressed in silent runs, the log says why.
- The plug-ins are heard first (2026-12-30; `docs/08-plugins/store.md`, section 4, "One that asks before it goes"). At `usUninstall`, before FinalTools
  is closed and before anything is taken away, the uninstaller runs `finaltools.exe --before-uninstall`. A plug-in that says so in
  its manifest is closed by the person and asks what it has to in its own window. Beside that stands a box with 不再等待 and 取消, gone with the answer, so
  that one that never says anything holds up nothing. The run ends with 1 where the person would rather
  stay, and then `Abort` leaves everything as it was. Any other end, a crash among them, holds up nothing. A silent run asks
  no plug-in and shows no window, and what the plug-ins keep outside FinalTools' own folder stays. The test variant takes `/HEARPLUGINS=1` to run it silently.
- The default screenshot program (2026-12-23). Setup registers FinalTools with Windows as a program that can open
  `ms-screenclip:` addresses: a class `FinalTools.ScreenClip`, `Software\FinalTools\Capabilities` and the name under
  `Software\RegisteredApplications`, all under HKCU, removed on uninstall, with `ChangesAssociations=yes`. Registering
  chooses nothing: Windows lets only the person change a default, so 截图与贴图 opens the page of Windows' settings for it
  (`snip.rs`). An address opens `finaltools.exe`, which hands a capture to the running copy. A copy that was not installed
  is not registered, and the page says so. The test variant of the script writes none of it.
- User data on uninstall: the wizard asks (default 否, keep); a silent uninstall keeps unless `/DELETEDATA=1`. Deleting
  removes exactly the folders the program creates under `%LOCALAPPDATA%inaltools` (today one, `launcher`, which
  holds every module's settings, the notes, the clipboard history and the log); anything the user put beside it stays, and the
  root is removed only when it is empty afterwards.
- Silent runs: `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /LOG=<file>` on both Setup and the uninstaller.

## Tests

- `tests/version_resource.rs`: the launcher cargo built is read with `FileVersionInfo` (PowerShell, i.e.
  `GetFileVersionInfo`): versions, parts and strings.
- `tests/installer.rs`: ISCC compiles the script with `/DTEST /DTestRunKey=Software\FinalTools\TestRun-<pid>` (AppId
  `FinalToolsTest`, `CreateUninstallRegKey=no`, no `[Icons]`, no `[Run]`, a window class nothing uses, a Run key of this
  run alone, the data root beside the install folder), twice: this version and the next patch. It installs into
  `%TEMP%\ft-installer-test-<pid>\app`, checks the files and that no uninstall entry exists; upgrades in place with the
  next version (same folder, one uninstall log, a stray file untouched); checks the choices a first install, an update and
  `/PLUGINS=` leave, a language and a file search that wait among them, what `/TOLD=` is told and in which language, and the exit code when they cannot be written; then uninstalls: a foreign Run
  value and the whole data root are kept; the own Run value is removed and `/DELETEDATA=1` removes `launcher` while
  the user's file beside it and the root stay; with only `launcher` under the root, the root goes too; and once with a program in the launcher's place that says a plug-in is to stay: nothing is gone. The folder and
  the key are removed at the end, after a failing run too (`HKCU\Software\FinalTools` only when nothing else is under
  it). It needs Inno Setup on the machine and fails with a message when it is absent.
- The gate (`src/gate.rs`) scans `Cargo.toml`, `build.rs`, `crates`, `src` and `tests`; `installer/` and `scripts/`
  are outside it, and the new tests name no registry function and no Run key path.

## By hand (what no test can do)

0. After an install, 设置 → 截图与贴图 → 在 Windows 设置中选择… : the page lists FinalTools for `MS-SCREENCLIP`; once it is
   chosen, note whether Win+Shift+S opens FinalTools too. Microsoft's pages do not say what that key does then.

1. Run the real installer: SmartScreen shows its warning for an unsigned, not yet known file (更多信息 → 仍要运行);
   compare the SHA-256 with `SHA256SUMS.txt`.
2. The window is FinalTools' own, in the language of Windows or of the settings, and changes with the choice on its first page; with `/CLASSIC=1` the dark wizard has the same steps; the program lands in `%LOCALAPPDATA%\Programs\FinalTools`; the Start menu
   has FinalTools; 关于 shows the version; Explorer's Details tab on `finaltools.exe` shows it.
3. Install over a running FinalTools: it closes before the files are replaced and starts again at the end.
4. 开机启动 is on after the first start; sign out and in: the installed copy starts.
5. Uninstall: asked about the data, 否 keeps `%LOCALAPPDATA%\FinalTools`; the Run value is gone when it pointed at
   the installed copy.
6. `scripts/release.ps1` without `-Publish` ends with the `gh` command printed and nothing published.
