; FinalTools installer, for Inno Setup 7 (https://jrsoftware.org/isinfo.php; a build-machine tool, not a dependency).
; Compiled by scripts\release.ps1:
;   ISCC.exe /DAppVersion=<x.y.z> /DExePath=<release finaltools.exe> /DShotPath=<ft-screenshot.exe> [/DSetupIcon=<.ico>] [/O<output folder>] installer\FinalTools.iss
; Per-user, no elevation: the program goes to %LOCALAPPDATA%\Programs\FinalTools ({userpf}, which Inno Setup maps to
; {localappdata}\Programs), the uninstall entry under the current user, a Start-menu shortcut, no desktop icon.
; User data stays where the program keeps it today, %LOCALAPPDATA%\FinalTools\launcher, whatever copy wrote it.
;
; /DTEST /DTestRunKey=<key under HKCU> builds the variant tests\installer.rs installs into a temporary folder: another
; AppId, no uninstall entry (CreateUninstallRegKey=no), no shortcut, no start at the end, a window class no program
; uses, the given test Run key instead of the real one, and a test data root beside the install folder. Nothing it
; touches is real.

#ifndef AppVersion
  #error AppVersion is not defined: pass /DAppVersion=x.y.z
#endif
#ifndef ExePath
  #error ExePath is not defined: pass /DExePath=<path to finaltools.exe>
#endif
#ifdef TEST
  #ifndef TestRunKey
    #error TEST needs TestRunKey: pass /DTestRunKey=Software\FinalTools\TestRun-<id>
  #endif
  #define MyAppId "FinalToolsTest"
  #define LauncherClass "FinalTools.LauncherTest"
  #define ShotClass "FinalTools.ScreenshotTest"
  #define RunKey TestRunKey
#else
  #ifndef ShotPath
    #error ShotPath is not defined: pass /DShotPath=<path to ft-screenshot.exe>
  #endif
  #define MyAppId "FinalTools"
  #define ShotClass "FinalTools.Screenshot"
  ; The launcher window's class (ft-launcher-win's instance::CLASS): one window per running FinalTools.
  #define LauncherClass "FinalTools.Launcher"
  ; Where 04's 开机启动 keeps its Run value "FinalTools" (src\autostart.rs); read here, deleted only on uninstall.
  #define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"
#endif

[Setup]
AppId={#MyAppId}
AppName=FinalTools
AppVersion={#AppVersion}
AppVerName=FinalTools {#AppVersion}
AppPublisher=The FinalTools contributors
AppPublisherURL=https://github.com/finalseries/FinalTools
AppSupportURL=https://github.com/finalseries/FinalTools/issues
AppUpdatesURL=https://github.com/finalseries/FinalTools/releases
VersionInfoVersion={#AppVersion}
VersionInfoDescription=FinalTools Setup
DefaultDirName={userpf}\FinalTools
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
SetupArchitecture=x64
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename=FinalTools-{#AppVersion}-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ShowLanguageDialog=no
UninstallDisplayName=FinalTools
UninstallDisplayIcon={app}\finaltools.exe
; A running FinalTools is asked to close by [Code] first, and Setup stops if it does not; Restart Manager stays as the
; net for anything else holding the files ("Setup uses Windows Restart Manager to detect, close, and restart
; applications"). The restart is ours ([Run]), not Restart Manager's.
CloseApplications=yes
RestartApplications=no
; The scheme below is registered: the shell is told at the end.
ChangesAssociations=yes
#ifdef SetupIcon
SetupIconFile={#SetupIcon}
#endif
#ifdef TEST
CreateUninstallRegKey=no
#endif

[Languages]
Name: "zh_cn"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"

[Files]
Source: "{#ExePath}"; DestDir: "{app}"; DestName: "finaltools.exe"; Flags: ignoreversion
#ifdef ShotPath
Source: "{#ShotPath}"; DestDir: "{app}"; DestName: "ft-screenshot.exe"; Flags: ignoreversion
#endif
Source: "{#SourcePath}\..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourcePath}\..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion

#ifndef TEST
[Icons]
Name: "{userprograms}\FinalTools"; Filename: "{app}\finaltools.exe"

[Registry]
; FinalTools as a program Windows can use for screenshots, for this user: a class for ms-screenclip: addresses and the
; capabilities the Settings page lists (https://learn.microsoft.com/en-us/windows/win32/shell/default-programs). Being
; listed changes no default; the person chooses in Settings (crates\ft-launcher-win\src\snip.rs reads these names). All
; of it goes on uninstall.
Root: HKCU; Subkey: "Software\Classes\FinalTools.ScreenClip"; ValueType: string; ValueName: ""; ValueData: "URL:FinalTools 截图"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\FinalTools.ScreenClip"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\FinalTools.ScreenClip\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\finaltools.exe,0"
Root: HKCU; Subkey: "Software\Classes\FinalTools.ScreenClip\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\finaltools.exe"" ""%1"""
Root: HKCU; Subkey: "Software\FinalTools"; Flags: uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\FinalTools\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "FinalTools"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\FinalTools\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "FinalTools 截图与贴图"
Root: HKCU; Subkey: "Software\FinalTools\Capabilities\UrlAssociations"; ValueType: string; ValueName: "ms-screenclip"; ValueData: "FinalTools.ScreenClip"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "FinalTools"; ValueData: "Software\FinalTools\Capabilities"; Flags: uninsdeletevalue

[Run]
; Started in every mode, a silent update included (no skipifsilent); the wizard shows it as a checked box. Not when
; Setup was started with /NOSTART=1: the update installing as FinalTools exits, because the person chose 退出
; ("{param:ParamName|DefaultValue}" "Embeds a command-line parameter value", the Constants help topic; a Check
; parameter takes "boolean expressions", the Check Parameters topic).
Filename: "{app}\finaltools.exe"; Description: "{cm:LaunchProgram,FinalTools}"; Flags: nowait postinstall; Check: not NoStart
#endif

[CustomMessages]
zh_cn.DeleteData=是否同时删除 FinalTools 的用户数据（设置、剪贴板历史、日志）？%n%n选择「否」将保留这些数据。
zh_cn.StillRunning=FinalTools 仍在运行，无法继续。请先退出 FinalTools，再重试。

[Code]
const
  WM_CLOSE = $0010;
  SYNCHRONIZE = $00100000;
  WAIT_OBJECT_0 = 0;
  { How long one FinalTools gets to end after WM_CLOSE: its one close path writes what waits, then exits. }
  CLOSE_WAIT_MS = 10000;
  { At most this many launcher windows are closed; each data folder has one. }
  MAX_LAUNCHERS = 20;

function GetWindowThreadProcessId(Wnd: HWND; var ProcessId: DWORD): DWORD;
  external 'GetWindowThreadProcessId@user32.dll stdcall';
function OpenProcess(DesiredAccess: DWORD; InheritHandle: Integer; ProcessId: DWORD): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Milliseconds: DWORD): DWORD;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Integer;
  external 'CloseHandle@kernel32.dll stdcall';

{ /NOSTART=1 on Setup's command line: FinalTools is not started at the end (an update installed as it exits). }
function NoStart: Boolean;
begin
  Result := ExpandConstant('{param:NOSTART|0}') = '1';
end;

{ Asks every running FinalTools to close the way its 退出 does (WM_CLOSE to the launcher window, REQ-407's one close
  path, so its data is written), and waits for each process to end. True when none is left. Restart Manager only sends
  session-end messages and forces the process after 30 s; this is gentler and first. }
function CloseRunningWindows(const WindowClass: String): Boolean;
var
  Wnd: HWND;
  Pid: DWORD;
  Proc: THandle;
  Seen: Integer;
begin
  Seen := 0;
  Wnd := FindWindowByClassName(WindowClass);
  while (Wnd <> 0) and (Seen < MAX_LAUNCHERS) do
  begin
    Seen := Seen + 1;
    Pid := 0;
    GetWindowThreadProcessId(Wnd, Pid);
    Log('FinalTools is running (process ' + IntToStr(Pid) + '); asking it to close');
    PostMessage(Wnd, WM_CLOSE, 0, 0);
    Proc := 0;
    if Pid <> 0 then
      Proc := OpenProcess(SYNCHRONIZE, 0, Pid);
    if Proc <> 0 then
    begin
      if WaitForSingleObject(Proc, CLOSE_WAIT_MS) <> WAIT_OBJECT_0 then
        Log('FinalTools process ' + IntToStr(Pid) + ' did not end within ' + IntToStr(CLOSE_WAIT_MS) + ' ms');
      CloseHandle(Proc);
    end
    else
      Sleep(1000);
    Wnd := FindWindowByClassName(WindowClass);
  end;
  Result := Wnd = 0;
end;

{ A FinalTools that did not close stops Setup or Uninstall here, before any file is touched: Abort from
  CurStepChanged(ssInstall) and from CurUninstallStepChanged(usUninstall) ends them (the Abort help topic). The
  message is suppressed in a silent run; the log says why. }
procedure CloseLaunchersOrStop;
begin
  { Let the host ask about outstanding work before closing any surviving helper. }
  if CloseRunningWindows('{#LauncherClass}') then
    if CloseRunningWindows('{#ShotClass}') then
      Exit;
  Log('FinalTools is still running; stopping before any file is replaced or removed');
  SuppressibleMsgBox(CustomMessage('StillRunning'), mbCriticalError, MB_OK, IDOK);
  Abort;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  { Just before the files are replaced; a failure before this leaves the running program untouched. }
  if CurStep = ssInstall then
    CloseLaunchersOrStop;
end;

{ The executable a Run value's command names: the quoted first token, or the first token up to a space (the same
  reading as ft-prefs-core's startup::exe_of). }
function ExeOfCommand(const Command: String): String;
var
  S: String;
  P: Integer;
begin
  S := TrimLeft(Command);
  if (Length(S) > 0) and (S[1] = '"') then
  begin
    Delete(S, 1, 1);
    P := Pos('"', S);
    if P > 0 then
      S := Copy(S, 1, P - 1);
  end
  else
  begin
    P := Pos(' ', S);
    if P > 0 then
      S := Copy(S, 1, P - 1);
  end;
  Result := S;
end;

{ 04's 开机启动 entry is removed only when it starts the copy being uninstalled; one that names another copy is kept. }
procedure RemoveOwnStartupEntry;
var
  Command: String;
begin
  if RegQueryStringValue(HKEY_CURRENT_USER, '{#RunKey}', 'FinalTools', Command) then
  begin
    if SameText(ExeOfCommand(Command), ExpandConstant('{app}\finaltools.exe')) then
    begin
      if RegDeleteValue(HKEY_CURRENT_USER, '{#RunKey}', 'FinalTools') then
        Log('startup entry removed')
      else
        Log('startup entry could not be removed');
    end
    else
      Log('startup entry starts another copy; kept');
  end;
end;

{ The root the program's data folders live under: %LOCALAPPDATA%\FinalTools (ft-launcher-win's
  storage::default_data_dir is <root>\launcher). The test variant uses a folder beside the install folder. }
function DataRoot: String;
begin
#ifdef TEST
  Result := AddBackslash(ExtractFileDir(ExpandConstant('{app}'))) + 'testdata';
#else
  Result := ExpandConstant('{localappdata}\FinalTools');
#endif
end;

{ Removes one folder the program owns under the data root, if it exists. }
procedure DeleteOwnedFolder(const Name: String);
var
  Folder: String;
begin
  Folder := AddBackslash(DataRoot) + Name;
  if not DirExists(Folder) then
    Exit;
  if DelTree(Folder, True, True, True) then
    Log('user data removed: ' + Name)
  else
    Log('user data not fully removed: ' + Name);
end;

{ Exactly the folders the program creates under the root (today one: launcher, holding every module's settings, the
  clipboard history and the log); anything the user put beside them stays, and the root goes only when it is empty. }
procedure DeleteOwnedData;
begin
  DeleteOwnedFolder('launcher');
  if DirExists(DataRoot) then
  begin
    if RemoveDir(DataRoot) then
      Log('data root removed (it was empty)')
    else
      Log('data root kept (not empty)');
  end;
end;

{ Keep is the default: a silent uninstall keeps unless /DELETEDATA=1 was given; the wizard asks, No preselected. }
function WantsDataDeleted: Boolean;
begin
  if ExpandConstant('{param:DELETEDATA|0}') = '1' then
    Result := True
  else if UninstallSilent then
    Result := False
  else
    Result := MsgBox(CustomMessage('DeleteData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  case CurUninstallStep of
    usUninstall:
      CloseLaunchersOrStop;
    usPostUninstall:
      begin
        RemoveOwnStartupEntry;
        if WantsDataDeleted then
          DeleteOwnedData;
      end;
  end;
end;
