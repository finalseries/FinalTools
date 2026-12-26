; FinalTools installer, for Inno Setup 7 (https://jrsoftware.org/isinfo.php; a build-machine tool, not a dependency).
; Compiled by scripts\release.ps1:
;   ISCC.exe /DAppVersion=<x.y.z> /DExePath=<release finaltools.exe> /DShotPath=<ft-screenshot.exe> [/DSetupIcon=<.ico>]
;     [/DSideImages=<.png>[,<.png>]] [/DCornerImages=<.png>[,<.png>]] [/O<output folder>] installer\FinalTools.iss
; What a person sees is FinalTools' own window, in its glass: Setup unpacks finaltools.exe into its temporary folder,
; starts it with --setup-ui (crates\ft-launcher-win\src\app\setup_ui.rs) and waits; that window runs this same Setup
; once more, silently, and Setup tells it how far it is in the file of /TOLD=. The steps: 欢迎 with the plug-ins to
; choose, the progress, 快捷键与默认截图程序 with how each stands, 完成. Nothing has to be chosen. What is chosen goes to
; <data root>\launcher\setup-choices.txt, which FinalTools takes over at its next start
; (crates\ft-launcher-win\src\app\setup.rs); its own page 快速设置 has the same things later.
; Where that window cannot be shown, while a screen reader runs, or with /CLASSIC=1, the wizard below has the same steps,
; always dark.
; A silent install writes the default plug-ins, a silent update nothing; /PLUGINS=<id>[,<id>] or /PLUGINS= says otherwise,
; and in an install a person sees which are checked at first.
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
WizardStyle=modern dark
DisableWelcomePage=no
DisableReadyPage=yes
#ifdef SideImages
WizardImageFile={#SideImages}
#endif
#ifdef CornerImages
WizardSmallImageFile={#CornerImages}
#endif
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

[InstallDelete]
; Versions up to 0.7.0 were also under MIT and put its text here; an upgrade takes it away.
Type: files; Name: "{app}\LICENSE-MIT"

[Files]
; First: Setup unpacks it before anything else, and files before it would have to be unpacked with it.
Source: "{#ExePath}"; DestDir: "{app}"; DestName: "finaltools.exe"; Flags: ignoreversion
#ifdef ShotPath
Source: "{#ShotPath}"; DestDir: "{app}"; DestName: "ft-screenshot.exe"; Flags: ignoreversion
#endif
Source: "{#SourcePath}\..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourcePath}\..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion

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

[Messages]
zh_cn.WelcomeLabel1=欢迎使用 FinalTools
zh_cn.FinishedHeadingLabel=FinalTools 已安装好

[CustomMessages]
zh_cn.WelcomeText=按一个快捷键，就能打开应用、查找剪贴板历史、截图并识别文字。%n只为当前用户安装，不需要管理员权限。
zh_cn.UpdateHeading=更新 FinalTools
zh_cn.UpdateText=将更新到 {#AppVersion}。你的设置、笔记、剪贴板历史和插件都会保留。%n%nFinalTools 如果正在运行，会先正常退出，更新后再打开。
zh_cn.Preparing=正在准备安装 FinalTools…
zh_cn.InstallButton=安装(&I)
zh_cn.UpdateButton=更新(&U)
zh_cn.PluginsHeading=一起安装插件
zh_cn.PluginsNote=插件在 FinalTools 启动后从 GitHub 下载，并校验签名。以后可以随时在设置里安装或移除。
zh_cn.PluginHere=%1（已安装）
zh_cn.VolumeText=分别调整播放设备和每个应用的音量
zh_cn.DisplayText=调整显示器的亮度、刷新率和 HDR
zh_cn.LocalSendText=和同一个局域网里的手机、平板、电脑互传文件
zh_cn.TinyImgText=在本机压缩图片，不上传
zh_cn.ImageGenText=用文字生成图片，需要 ChatGPT 账号或 OpenAI API 密钥，提示词会发送给 OpenAI
zh_cn.KeysCaption=快捷键与默认截图程序
zh_cn.KeysText=看看这几项是否可用。都可以跳过，以后在「设置 › 快速设置」里再改。
zh_cn.Summon=呼出快捷键
zh_cn.SummonText=打开 FinalTools 的输入窗
zh_cn.Capture=截图快捷键
zh_cn.CaptureText=框选屏幕并截图
zh_cn.NoKey=不设置
zh_cn.KeyFree=✓ 已设好，可以使用
zh_cn.KeyTaken=● 已被其他程序占用，请换一个
zh_cn.KeyTakenSnip=● 现在由系统截图占用，把下面的默认截图程序改为 FinalTools 就能用
zh_cn.KeyTakenSummon=● 已被其他程序占用，请换一个，或勾选下面的抢回
zh_cn.KeyTakenBack=✓ 已被其他程序占用，将由 FinalTools 抢回使用
zh_cn.KeySame=● 与另一个快捷键相同，请换一个
zh_cn.KeyOwn=● FinalTools 的其他功能也在用，请换一个
zh_cn.KeyNone=○ 未设置
zh_cn.TakeBack=抢回：让 FinalTools 先收到这个快捷键
zh_cn.Snip=Windows 默认截图程序
zh_cn.SnipYes=✓ 已设好：FinalTools
zh_cn.SnipNo=○ 未设置：现在由其他程序截图
zh_cn.SnipHow=Windows 只允许由你本人更改：在打开的页面里找到 MS-SCREENCLIP，改为 FinalTools。改好后这里会自动显示。
zh_cn.SnipButton=打开 Windows 设置
zh_cn.SnipFailed=无法打开 Windows 设置。请手动打开「设置 → 应用 → 默认应用」。
zh_cn.NotSaved=选择没有保存，可能是数据文件夹无法写入。可以重试，或取消保存，以后在设置里再改。
zh_cn.NotChosen=文件已装好，但选择没有保存，可能是数据文件夹无法写入。
zh_cn.FinishedKey=按 %1 打开 FinalTools。
zh_cn.FinishedPlugins=选择的插件会在启动后自动下载并装好。
zh_cn.FinishedLater=快捷键、默认截图程序和插件，以后都可以在「设置 › 快速设置」里查看和更改。
zh_cn.DeleteData=是否同时删除 FinalTools 的用户数据（包括笔记、设置、剪贴板历史、日志）？%n%n选择「否」将保留这些数据。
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

{ One line for the window that runs this Setup silently (/TOLD=<file>): a word, a tab, what it is about. }
procedure Tell(const Name, Value: String);
var
  Line: TArrayOfString;
begin
  if ExpandConstant('{param:TOLD|}') = '' then
    Exit;
  SetArrayLength(Line, 1);
  Line[0] := Name + #9 + Value;
  if not SaveStringsToUTF8FileWithoutBOM(ExpandConstant('{param:TOLD|}'), Line, True) then
    Log('the window of this installation could not be told: ' + Name);
end;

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
  if FindWindowByClassName('{#LauncherClass}') <> 0 then
    Tell('closed', '');
  if CloseRunningWindows('{#LauncherClass}') then
    if CloseRunningWindows('{#ShotClass}') then
      Exit;
  Log('FinalTools is still running; stopping before any file is replaced or removed');
  Tell('failed', CustomMessage('StillRunning'));
  SuppressibleMsgBox(CustomMessage('StillRunning'), mbCriticalError, MB_OK, IDOK);
  Abort;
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
function DataRootFor(const AppFolder: String): String;
begin
#ifdef TEST
  Result := AddBackslash(ExtractFileDir(AppFolder)) + 'testdata';
#else
  Result := ExpandConstant('{localappdata}\FinalTools');
#endif
end;

function DataRoot: String;
begin
  { The wizard asks before the constant is there. }
  if IsUninstaller then
    Result := DataRootFor(ExpandConstant('{app}'))
  else
    Result := DataRootFor(WizardDirValue);
end;

{ ------------------------------------------------------------------------------------------------------ the wizard }

const
  PLUGINS = 5;
  { How many of them, from the first on, a first install has checked. }
  PLUGINS_CHOSEN = 4;
  { The host API of the plug-ins, and the most bytes of a plugin.json that are read: API and MAX_MANIFEST of
    crates/ft-plugin-core, which a test there holds against these. }
  PLUGIN_API = '2';
  MAX_MANIFEST = 65536;
  { Combinations as ft-launcher-win's takeback::pack makes them: the key, and a bit for each modifier. }
  WITH_CTRL = $10000;
  WITH_ALT = $20000;
  WITH_SHIFT = $40000;
  WITH_WIN = $80000;
  VK_SPACE = $20;
  MOD_ALT = 1;
  MOD_CONTROL = 2;
  MOD_SHIFT = 4;
  MOD_WIN = 8;
  MOD_NOREPEAT = $4000;
  PROBE_ID = $2A00;
  LOOK_MS = 1000;
  { Exit code of a silent run: the files are in place, the choices of its command line could not be written. }
  NOT_CHOSEN = 10;
  SPI_GETSCREENREADER = $0046;
  DWMWA_WINDOW_CORNER_PREFERENCE = 33;
  DWMWCP_ROUND = 2;
  ASSOCF_IS_PROTOCOL = $1000;
  ASSOCSTR_PROGID = 20;

type
  TKeyRow = record
    Combo: TNewComboBox;
    Status: TNewStaticText;
    Values: array of Integer;
    { The combination the person chose; 0 while they leave the row to what is in force, the first of the list. The two
      can be the same for a time, as what is in force changes. }
    Wanted: Integer;
    { The person chose in this row. }
    Touched: Boolean;
  end;

var
  { This version goes over an installed one. }
  Updating: Boolean;
  { The person was asked about the plug-ins here before: what is not there now they do not want. }
  AskedBefore: Boolean;
  PluginBoxes: array of TNewCheckBox;
  KeysPage: TWizardPage;
  Summon, Capture: TKeyRow;
  { The capture's combination in force: while another program takes Windows' screenshots, and while FinalTools does. }
  CaptureOwn, CaptureDefault: Integer;
  CaptureOwnName, CaptureDefaultName: String;
  { What else of FinalTools has a combination: closed, it holds none of them, so they look free. }
  OtherKeys: array of Integer;
  { Chosen for the capture at an earlier install and not taken over yet. }
  CaptureNext: Integer;
  CaptureNextName: String;
  TakeBackOn, Chosen: Boolean;
  { What was chosen could not be written, and the person went on; of a silent run, that it could not be. }
  NotSaved: Boolean;
  { The program said what is in force and what still waits. }
  KeysRead: Boolean;
  TakeBackTouched: Boolean;
  TakeBackBox: TNewCheckBox;
  SnipStatus: TNewStaticText;
  LookTimer: NativeUInt;
  ToldPercent: Integer;

function RegisterHotKey(Wnd: HWND; Id: Integer; Modifiers, Key: UINT): BOOL;
  external 'RegisterHotKey@user32.dll stdcall';
function UnregisterHotKey(Wnd: HWND; Id: Integer): BOOL;
  external 'UnregisterHotKey@user32.dll stdcall';
function SetTimer(Wnd: HWND; Id: NativeUInt; Elapse: UINT; Proc: NativeInt): NativeUInt;
  external 'SetTimer@user32.dll stdcall';
function SystemParametersInfo(Action, Param: UINT; var Value: BOOL; WinIni: UINT): BOOL;
  external 'SystemParametersInfoW@user32.dll stdcall';
function DwmSetWindowAttribute(Wnd: HWND; Attribute: DWORD; var Value: Integer; Size: DWORD): Integer;
  external 'DwmSetWindowAttribute@dwmapi.dll stdcall';
function KillTimer(Wnd: HWND; Id: NativeUInt): BOOL;
  external 'KillTimer@user32.dll stdcall';
function AssocQueryString(Flags, Str: DWORD; Assoc, Extra: String; Text: String; var Size: DWORD): Integer;
  external 'AssocQueryStringW@shlwapi.dll stdcall';

function PluginId(I: Integer): String;
begin
  case I of
    0: Result := 'volume';
    1: Result := 'display';
    2: Result := 'localsend';
    3: Result := 'tinyimg';
  else
    Result := 'imagegen';
  end;
end;

function PluginName(I: Integer): String;
begin
  case I of
    0: Result := '音量';
    1: Result := '显示器亮度';
    2: Result := 'LocalSend 互传';
    3: Result := 'TinyImg';
  else
    Result := 'AI 生图';
  end;
end;

function PluginText(I: Integer): String;
begin
  case I of
    0: Result := CustomMessage('VolumeText');
    1: Result := CustomMessage('DisplayText');
    2: Result := CustomMessage('LocalSendText');
    3: Result := CustomMessage('TinyImgText');
  else
    Result := CustomMessage('ImageGenText');
  end;
end;

function DataFolder: String;
begin
  Result := AddBackslash(DataRoot) + 'launcher';
end;

{ What plugin.json says of its program: "entry" of its outermost object, where "api" beside it is the one this version of
  FinalTools runs; or nothing, as when the file is cut short or longer than FinalTools reads. Read byte by byte: the file is
  UTF-8, and every sign that counts here is ASCII. }
function PluginEntry(Manifest: String): String;
var
  Json: AnsiString;
  Text, Key, Entry, Api: String;
  I, C, Depth, Size: Integer;
  Value: Boolean;
begin
  Result := '';
  if not FileSize(Manifest, Size) then
    Exit;
  if Size > MAX_MANIFEST then
    Exit;
  if not LoadStringFromFile(Manifest, Json) then
    Exit;
  Key := '';
  Entry := '';
  Api := '';
  Depth := 0;
  Value := False;
  I := 1;
  while I <= Length(Json) do
  begin
    C := Ord(Json[I]);
    if (C = 123) or (C = 91) then        { an object or a list begins }
      Depth := Depth + 1
    else if (C = 125) or (C = 93) then   { and ends }
      Depth := Depth - 1
    else if C = 58 then                  { a colon: the value of the name before it }
      Value := True
    else if C = 44 then                  { a comma: the next name }
      Value := False
    else if C = 34 then                  { a text, up to the next quotation mark that is not escaped }
    begin
      Text := '';
      I := I + 1;
      while I <= Length(Json) do
      begin
        C := Ord(Json[I]);
        if C = 34 then
          Break;
        if C = 92 then                   { a backslash: the sign after it, or with a u its number in 4 digits }
        begin
          I := I + 1;
          if I > Length(Json) then
            Exit;
          C := Ord(Json[I]);
          if C = 117 then
          begin
            if I + 4 > Length(Json) then
              Exit;
            C := StrToIntDef('$' + Chr(Ord(Json[I + 1])) + Chr(Ord(Json[I + 2])) + Chr(Ord(Json[I + 3])) + Chr(Ord(Json[I + 4])), -1);
            if C < 0 then
              Exit;
            I := I + 4;
          end
          else if (C <> 34) and (C <> 47) and (C <> 92) then
            C := 32;                     { a line break or the like, which no name has }
        end;
        Text := Text + Chr(C);
        I := I + 1;
      end;
      if I > Length(Json) then
        Exit;
      if Depth = 1 then
      begin
        if not Value then
          Key := Text
        else if Key = 'entry' then
          Entry := Text
        else if Key = 'api' then
          Exit;                          { a text is no number }
      end;
    end
    else if (C > 32) and (Depth = 1) and Value and (Key = 'api') then
      Api := Api + Chr(C);
    I := I + 1;
  end;
  if (Depth = 0) and (Api = PLUGIN_API) then
    Result := Entry;
end;

{ With its program: one without it is broken, or was made for another version, and can be installed anew. }
function PluginHere(I: Integer): Boolean;
var
  Folder, Entry: String;
begin
  Folder := DataFolder + '\plugins\' + PluginId(I) + '\';
  Entry := PluginEntry(Folder + 'plugin.json');
  Result := (ExtractFileExt(Entry) = '.exe') and (ExtractFileName(Entry) = Entry) and FileExists(Folder + Entry);
end;

{ Whether /PLUGINS= was given at all, and whether it names this one. }
function PluginsGiven: Boolean;
begin
  Result := ExpandConstant('{param:PLUGINS|-}') <> '-';
end;

function PluginGiven(I: Integer): Boolean;
begin
  Result := Pos(',' + PluginId(I) + ',', ',' + Lowercase(ExpandConstant('{param:PLUGINS|-}')) + ',') > 0;
end;

function ChoicesFile: String;
begin
  Result := DataFolder + '\setup-choices.txt';
end;

{ Whether an earlier install left this choice, a whole line, and FinalTools has not taken it over yet. }
function ChoiceLeft(const Choice: String): Boolean;
var
  Lines: TArrayOfString;
  I: Integer;
begin
  Result := False;
  if LoadStringsFromFile(ChoicesFile, Lines) then
    for I := 0 to GetArrayLength(Lines) - 1 do
      Result := Result or (Lines[I] = Choice);
end;

{ Chosen at an earlier install and still to be fetched. }
function PluginWaits(I: Integer): Boolean;
begin
  Result := ChoiceLeft('plugin' + #9 + PluginId(I));
end;

{ The plug-ins to install, in the order shown: those checked; of a silent run, those /PLUGINS names, here or not, since
  only FinalTools knows whether one that is here can be loaded, else the default of a first install, and after an earlier
  one what of its choice is still to be fetched. }
function PluginWanted(I: Integer): Boolean;
begin
  if WizardSilent and PluginsGiven then
    Result := PluginGiven(I)
  else if WizardSilent then
    Result := (PluginWaits(I) or ((I < PLUGINS_CHOSEN) and not AskedBefore)) and not Updating and not PluginHere(I)
  else
    Result := PluginBoxes[I].Checked and not PluginHere(I);
end;

{ A first install, or one after which FinalTools was not started yet: it pins the first plug-ins at its next start. }
function PinsWanted: Boolean;
begin
  Result := (not Updating and not AskedBefore) or ChoiceLeft('pins');
end;

procedure AddLine(var Lines: TArrayOfString; const Line: String);
var
  N: Integer;
begin
  N := GetArrayLength(Lines);
  SetArrayLength(Lines, N + 1);
  Lines[N] := Line;
end;

procedure RegisterPreviousData(PreviousDataKey: Integer);
begin
  if AskedBefore or not WizardSilent or PluginsGiven then
    SetPreviousData(PreviousDataKey, 'PluginsAsked', '1');
end;

function NewText(Parent: TWinControl; const Caption: String; Left, Top, Width: Integer): TNewStaticText;
begin
  Result := TNewStaticText.Create(WizardForm);
  Result.Parent := Parent;
  Result.AutoSize := False;
  Result.WordWrap := True;
  Result.ShowAccelChar := False;
  Result.SetBounds(Left, Top, Width, ScaleY(16));
  Result.Caption := Caption;
  Result.AdjustHeight;
end;

function Below(Control: TControl; Space: Integer): Integer;
begin
  Result := Control.Top + Control.Height + ScaleY(Space);
end;

{ The colour of a status: 0 set, 1 taken, 2 not set. With high contrast the system's own. }
procedure Tint(Text: TNewStaticText; Kind: Integer);
var
  Light, Dark: Integer;
begin
  if HighContrastActive then
    Exit;
  case Kind of
    0: begin Light := $327D2E; Dark := $84C781; end;
    1: begin Light := $0953B4; Dark := $4DB7FF; end;
  else
    begin Light := $606060; Dark := $B0B0B0; end;
  end;
  { Else a dark style draws its own colour. }
  Text.StyleElements := [seClient, seBorder];
  if IsDarkInstallMode then Text.Font.Color := Dark else Text.Font.Color := Light;
end;

procedure MakeWelcome;
var
  Page: TWinControl;
  Heading, Text: TNewStaticText;
  Box: TNewCheckBox;
  I, Left, Width, Y: Integer;
begin
  Page := WizardForm.WelcomePage;
  Left := WizardForm.WelcomeLabel2.Left;
  Width := WizardForm.WelcomeLabel2.Width;
  if Updating then
  begin
    WizardForm.WelcomeLabel1.Caption := CustomMessage('UpdateHeading');
    WizardForm.WelcomeLabel2.Caption := CustomMessage('UpdateText');
  end
  else
    WizardForm.WelcomeLabel2.Caption := CustomMessage('WelcomeText');
  WizardForm.WelcomeLabel1.AdjustHeight;
  WizardForm.WelcomeLabel2.Top := Below(WizardForm.WelcomeLabel1, 0);
  WizardForm.WelcomeLabel2.AdjustHeight;
  Heading := NewText(Page, CustomMessage('PluginsHeading'), Left, Below(WizardForm.WelcomeLabel2, 12), Width);
  Heading.Font.Style := [fsBold];
  Heading.AdjustHeight;
  Y := Below(Heading, 4);
  SetArrayLength(PluginBoxes, PLUGINS);
  for I := 0 to PLUGINS - 1 do
  begin
    Box := TNewCheckBox.Create(WizardForm);
    Box.Parent := Page;
    Box.SetBounds(Left, Y, Width, ScaleY(20));
    Box.Caption := PluginName(I);
    if PluginHere(I) then
    begin
      Box.Caption := FmtMessage(CustomMessage('PluginHere'), [PluginName(I)]);
      Box.Checked := True;
      Box.Enabled := False;
    end
    else if PluginsGiven then
      Box.Checked := PluginGiven(I)
    else
      Box.Checked := PluginWaits(I) or ((I < PLUGINS_CHOSEN) and not AskedBefore);
    PluginBoxes[I] := Box;
    Text := NewText(Page, PluginText(I), Left + ScaleX(18), Below(Box, 0), Width - ScaleX(18));
    Tint(Text, 2);
    { All of them and the note fit the page. }
    Y := Below(Text, 3);
  end;
  Text := NewText(Page, CustomMessage('PluginsNote'), Left, Y + ScaleY(4), Width);
  Tint(Text, 2);
end;

function IsOther(Value: Integer): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 0 to GetArrayLength(OtherKeys) - 1 do
    Result := Result or (OtherKeys[I] = Value);
end;

{ The first is what is in force; of the others none twice, and none that something else of FinalTools has. }
procedure AddKey(var Row: TKeyRow; Value: Integer; const Name: String);
var
  I, N: Integer;
begin
  N := GetArrayLength(Row.Values);
  if (N > 0) and ((Value = 0) or IsOther(Value)) then
    Exit;
  for I := 0 to N - 1 do
    if Row.Values[I] = Value then
      Exit;
  SetArrayLength(Row.Values, N + 1);
  Row.Values[N] := Value;
  Row.Combo.Items.Add(Name);
end;

function KeyOf(const Row: TKeyRow): Integer;
begin
  if Row.Combo.ItemIndex < 0 then Result := 0 else Result := Row.Values[Row.Combo.ItemIndex];
end;

{ Chooses what the person wanted, or what is in force. }
procedure ShowWanted(var Row: TKeyRow);
var
  I: Integer;
begin
  Row.Combo.ItemIndex := 0;
  for I := 1 to GetArrayLength(Row.Values) - 1 do
    if (Row.Wanted <> 0) and (Row.Values[I] = Row.Wanted) then
      Row.Combo.ItemIndex := I;
end;

{ The summon and the capture have one combination: only one of them would get it. }
function Clash: Boolean;
begin
  Result := (KeyOf(Summon) <> 0) and (KeyOf(Summon) = KeyOf(Capture));
end;

{ Whether no program holds the combination now: it is taken for a moment and given back. FinalTools itself was closed
  before its files were replaced. }
function KeyIsFree(Value: Integer): Boolean;
var
  Modifiers: UINT;
begin
  Modifiers := MOD_NOREPEAT;
  if Value and WITH_ALT <> 0 then Modifiers := Modifiers or MOD_ALT;
  if Value and WITH_CTRL <> 0 then Modifiers := Modifiers or MOD_CONTROL;
  if Value and WITH_SHIFT <> 0 then Modifiers := Modifiers or MOD_SHIFT;
  if Value and WITH_WIN <> 0 then Modifiers := Modifiers or MOD_WIN;
  Result := RegisterHotKey(0, PROBE_ID, Modifiers, Value and $FFFF);
  if Result then
    UnregisterHotKey(0, PROBE_ID);
end;

function SnipIsOurs: Boolean;
var
  Text: String;
  Size: DWORD;
begin
  Size := 260;
  SetLength(Text, Size);
  Result := AssocQueryString(ASSOCF_IS_PROTOCOL, ASSOCSTR_PROGID, 'ms-screenclip', '', Text, Size) = 0;
  if Result then
    Result := SameText(Copy(Text, 1, Size - 1), 'FinalTools.ScreenClip');
end;

{ Only what differs is written, so that nothing flickers. }
procedure Say(Text: TNewStaticText; const Message: String; Kind: Integer);
begin
  if Text.Caption <> CustomMessage(Message) then
  begin
    Text.Caption := CustomMessage(Message);
    Tint(Text, Kind);
  end;
end;

procedure SayKey(const Row: TKeyRow; const Taken: String; TakenBack: Boolean);
begin
  if KeyOf(Row) = 0 then
    Say(Row.Status, 'KeyNone', 2)
  else if Clash then
    Say(Row.Status, 'KeySame', 1)
  else if IsOther(KeyOf(Row)) then
    Say(Row.Status, 'KeyOwn', 1)
  else if KeyIsFree(KeyOf(Row)) then
    Say(Row.Status, 'KeyFree', 0)
  else if TakenBack then
    Say(Row.Status, 'KeyTakenBack', 0)
  else
    Say(Row.Status, Taken, 1);
end;

{ The capture's combinations. Its own, the first, follows Windows' choice while the person set none, so the list is made
  anew as that changes; what they chose here stays chosen by its value. }
procedure FollowSnip(Ours: Boolean);
begin
  Chosen := Ours;
  SetArrayLength(Capture.Values, 0);
  Capture.Combo.Items.Clear;
  if Ours then
    AddKey(Capture, CaptureDefault, CaptureDefaultName)
  else
    AddKey(Capture, CaptureOwn, CaptureOwnName);
  AddKey(Capture, WITH_ALT or WITH_SHIFT or Ord('S'), 'Alt+Shift+S');
  AddKey(Capture, WITH_ALT or WITH_SHIFT or Ord('A'), 'Alt+Shift+A');
  AddKey(Capture, WITH_CTRL or WITH_ALT or Ord('S'), 'Ctrl+Alt+S');
  AddKey(Capture, WITH_CTRL or WITH_SHIFT or Ord('1'), 'Ctrl+Shift+1');
  AddKey(Capture, CaptureNext, CaptureNextName);
  ShowWanted(Capture);
end;

procedure Look;
var
  Ours: Boolean;
begin
  Ours := SnipIsOurs;
  if Ours <> Chosen then
    FollowSnip(Ours);
  if Ours then Say(SnipStatus, 'SnipYes', 0) else Say(SnipStatus, 'SnipNo', 2);
  SayKey(Summon, 'KeyTakenSummon', TakeBackOn or TakeBackBox.Checked);
  TakeBackBox.Visible := not TakeBackOn and (TakeBackBox.Checked or not KeyIsFree(KeyOf(Summon)));
  if (KeyOf(Capture) = (WITH_ALT or WITH_SHIFT or Ord('S'))) and not Ours then
    SayKey(Capture, 'KeyTakenSnip', False)
  else
    SayKey(Capture, 'KeyTaken', False);
end;

procedure KeyChosen(Sender: TObject);
begin
  if Sender = Summon.Combo then
  begin
    Summon.Touched := True;
    if Summon.Combo.ItemIndex > 0 then Summon.Wanted := KeyOf(Summon) else Summon.Wanted := 0;
  end
  else
  begin
    Capture.Touched := True;
    if Capture.Combo.ItemIndex > 0 then Capture.Wanted := KeyOf(Capture) else Capture.Wanted := 0;
  end;
  Look;
end;

procedure TakeBackChosen(Sender: TObject);
begin
  TakeBackTouched := True;
  Look;
end;

procedure OnLookTimer(Wnd: HWND; Msg: UINT; Id: NativeUInt; Time: DWORD);
begin
  Look;
end;

procedure StopLooking;
begin
  if LookTimer <> 0 then
    KillTimer(0, LookTimer);
  LookTimer := 0;
end;

procedure OpenSnipSettings(Sender: TObject);
var
  Code: Integer;
  Page: String;
begin
  Page := 'ms-settings:defaultapps';
  if RegValueExists(HKEY_CURRENT_USER, 'Software\RegisteredApplications', 'FinalTools') then
    Page := Page + '?registeredAppUser=FinalTools';
  if not ShellExec('open', Page, '', '', SW_SHOWNORMAL, ewNoWait, Code) then
    MsgBox(CustomMessage('SnipFailed'), mbInformation, MB_OK);
end;

function NewRow(const Caption, Text: String; Y: Integer): TNewStaticText;
var
  Heading: TNewStaticText;
begin
  Heading := NewText(KeysPage.Surface, CustomMessage(Caption), 0, Y, KeysPage.SurfaceWidth - ScaleX(190));
  Heading.Font.Style := [fsBold];
  Heading.AdjustHeight;
  Result := NewText(KeysPage.Surface, CustomMessage(Text), 0, Below(Heading, 3), KeysPage.SurfaceWidth - ScaleX(190));
  Tint(Result, 2);
end;

procedure NewKeyRow(var Row: TKeyRow; const Caption, Text: String; Y: Integer);
var
  Under: TNewStaticText;
begin
  Under := NewRow(Caption, Text, Y);
  Row.Combo := TNewComboBox.Create(WizardForm);
  Row.Combo.Parent := KeysPage.Surface;
  Row.Combo.Style := csDropDownList;
  Row.Combo.SetBounds(KeysPage.SurfaceWidth - ScaleX(170), Y, ScaleX(170), Row.Combo.Height);
  Row.Combo.OnChange := @KeyChosen;
  Row.Status := NewText(KeysPage.Surface, '', 0, Below(Under, 4), KeysPage.SurfaceWidth);
  Row.Status.Height := ScaleY(18);
end;

function NewLine(Y: Integer): Integer;
var
  Line: TBevel;
begin
  Line := TBevel.Create(WizardForm);
  Line.Parent := KeysPage.Surface;
  Line.Shape := bsTopLine;
  Line.SetBounds(0, Y, KeysPage.SurfaceWidth, ScaleY(2));
  Result := Y + ScaleY(14);
end;

procedure MakeKeysPage;
var
  Under: TNewStaticText;
  Button: TNewButton;
  Y: Integer;
begin
  KeysPage := CreateCustomPage(wpInfoAfter, CustomMessage('KeysCaption'), CustomMessage('KeysText'));
  NewKeyRow(Summon, 'Summon', 'SummonText', 0);
  TakeBackBox := TNewCheckBox.Create(WizardForm);
  TakeBackBox.Parent := KeysPage.Surface;
  TakeBackBox.SetBounds(0, Below(Summon.Status, 2), KeysPage.SurfaceWidth, ScaleY(20));
  TakeBackBox.Caption := CustomMessage('TakeBack');
  TakeBackBox.OnClick := @TakeBackChosen;
  Y := NewLine(Below(TakeBackBox, 8));
  NewKeyRow(Capture, 'Capture', 'CaptureText', Y);
  Y := NewLine(Below(Capture.Status, 10));
  Under := NewRow('Snip', 'SnipHow', Y);
  SnipStatus := NewText(KeysPage.Surface, '', 0, Below(Under, 4), KeysPage.SurfaceWidth);
  SnipStatus.Height := ScaleY(18);
  Button := TNewButton.Create(WizardForm);
  Button.Parent := KeysPage.Surface;
  Button.Caption := CustomMessage('SnipButton');
  Button.SetBounds(KeysPage.SurfaceWidth - ScaleX(170), Y, ScaleX(170), WizardForm.NextButton.Height);
  Button.OnClick := @OpenSnipSettings;
end;

{ The combinations in force, as the installed program reads its settings (--setup-keys), else its defaults: then
  KeysRead stays False. }
procedure ReadKeys;
var
  OutFile, Line, Name: String;
  Lines: TArrayOfString;
  Code, I, N, P, Value, SummonValue: Integer;
  SummonName, SummonNextName: String;
begin
  SummonValue := WITH_ALT or VK_SPACE;
  SummonName := 'Alt+Space';
  CaptureOwn := WITH_CTRL or Ord('1');
  CaptureOwnName := 'Ctrl+1';
  CaptureDefault := WITH_ALT or WITH_SHIFT or Ord('S');
  CaptureDefaultName := 'Alt+Shift+S';
  OutFile := ExpandConstant('{tmp}\keys.txt');
  if Exec(ExpandConstant('{app}\finaltools.exe'), '--data-dir "' + DataFolder + '" --setup-keys "' + OutFile + '"', '', SW_HIDE, ewWaitUntilTerminated, Code)
    and (Code = 0) and LoadStringsFromFile(OutFile, Lines) then
  begin
    KeysRead := True;
    { A capture that is not there was cleared by the person. }
    CaptureOwn := 0;
    CaptureDefault := 0;
    CaptureOwnName := CustomMessage('NoKey');
    CaptureDefaultName := CaptureOwnName;
    for I := 0 to GetArrayLength(Lines) - 1 do
    begin
      Line := Lines[I];
      if Line = 'take_back' then
        TakeBackOn := True;
      if Line = 'next_take_back' then
        TakeBackBox.Checked := True;
      P := Pos(#9, Line);
      if P = 0 then
        Continue;
      Name := Copy(Line, 1, P - 1);
      Delete(Line, 1, P);
      P := Pos(#9, Line);
      Value := StrToIntDef(Copy(Line, 1, P - 1), 0);
      Delete(Line, 1, P);
      case Name of
        'summon': begin SummonValue := Value; SummonName := Line; end;
        'capture': begin CaptureOwn := Value; CaptureOwnName := Line; end;
        'capture_default': begin CaptureDefault := Value; CaptureDefaultName := Line; end;
        'next_summon': begin Summon.Wanted := Value; SummonNextName := Line; end;
        'next_capture': begin Capture.Wanted := Value; CaptureNext := Value; CaptureNextName := Line; end;
        'other':
          begin
            N := GetArrayLength(OtherKeys);
            SetArrayLength(OtherKeys, N + 1);
            OtherKeys[N] := Value;
          end;
      end;
    end;
  end
  else
    Log('the combinations in force could not be asked for; the defaults are shown');
  AddKey(Summon, SummonValue, SummonName);
  AddKey(Summon, WITH_ALT or VK_SPACE, 'Alt+Space');
  AddKey(Summon, WITH_CTRL or WITH_ALT or VK_SPACE, 'Ctrl+Alt+Space');
  AddKey(Summon, WITH_ALT or WITH_SHIFT or VK_SPACE, 'Alt+Shift+Space');
  AddKey(Summon, WITH_CTRL or WITH_SHIFT or VK_SPACE, 'Ctrl+Shift+Space');
  AddKey(Summon, Summon.Wanted, SummonNextName);
  ShowWanted(Summon);
  FollowSnip(SnipIsOurs);
end;

{ The hotkeys of an earlier install that FinalTools has not taken over yet, as they are in the file: a silent run asks
  about none, and where they could not be read the page does not show them, so those the person did not choose anew
  stay. False when there is a file that cannot be read now. }
function KeepHotkeys(var Lines: TArrayOfString): Boolean;
var
  Was: TArrayOfString;
  I: Integer;
begin
  Result := not FileExists(ChoicesFile) or LoadStringsFromFile(ChoicesFile, Was);
  for I := 0 to GetArrayLength(Was) - 1 do
    if ((Pos('summon' + #9, Was[I]) = 1) and not Summon.Touched)
      or ((Pos('capture' + #9, Was[I]) = 1) and not Capture.Touched)
      or ((Was[I] = 'take_back') and not TakeBackTouched) then
      AddLine(Lines, Was[I]);
end;

{ One choice a line, a tab between its parts; FinalTools takes the file over and removes it. Of the combinations only
  what was changed: the first of each list is what holds already. Written after the files, and whole again as the page
  is left. Of two that are the same neither: what is in force stays. A silent update leaves what an earlier install
  wrote. False when it could not be written. }
function WriteChoices: Boolean;
var
  I: Integer;
  Lines: TArrayOfString;
begin
  Result := True;
  if WizardSilent and Updating and not PluginsGiven then
    Exit;
  if PinsWanted then
    AddLine(Lines, 'pins');
  for I := 0 to PLUGINS - 1 do
    if PluginWanted(I) then
      AddLine(Lines, 'plugin' + #9 + PluginId(I));
  if WizardSilent or not KeysRead then
    Result := KeepHotkeys(Lines);
  if not WizardSilent then
  begin
    if (Summon.Combo.ItemIndex > 0) and not Clash then
      AddLine(Lines, 'summon' + #9 + IntToStr(KeyOf(Summon)));
    if TakeBackBox.Checked and (KeysRead or TakeBackTouched) then
      AddLine(Lines, 'take_back');
    if (Capture.Combo.ItemIndex > 0) and not Clash then
      AddLine(Lines, 'capture' + #9 + IntToStr(KeyOf(Capture)));
  end;
  if not Result then
    Log('the choices of an earlier install could not be read; they are left')
  else if GetArrayLength(Lines) = 0 then
    Result := not FileExists(ChoicesFile) or DeleteFile(ChoicesFile)
  else
    Result := ForceDirectories(DataFolder) and SaveStringsToFile(ChoicesFile, Lines, False);
  if not Result then
    Log('the choices could not be written; FinalTools starts with its defaults');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  case CurStep of
    { Just before the files are replaced; a failure before this leaves the running program untouched. }
    ssInstall:
      begin
        Updating := FileExists(ExpandConstant('{app}\finaltools.exe'));
        CloseLaunchersOrStop;
      end;
    ssPostInstall:
      begin
        if not WizardSilent then
          ReadKeys;
        NotSaved := not WriteChoices;
        { With pages, the person is asked as the page is left. }
        if WizardSilent and NotSaved then
          Tell('failed', CustomMessage('NotChosen'));
        Tell('app', ExpandConstant('{app}'));
      end;
  end;
end;

function GetCustomSetupExitCode: Integer;
begin
  if WizardSilent and NotSaved then Result := NOT_CHOSEN else Result := 0;
end;

procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
var
  Percent: Integer;
begin
  if MaxProgress <= 0 then
    Exit;
  Percent := Round(CurProgress * 100.0 / MaxProgress);
  if Percent <> ToldPercent then
    Tell('percent', IntToStr(Percent));
  ToldPercent := Percent;
end;

{ Where FinalTools is installed, or will be, before the wizard is there to ask. }
function AppFolder: String;
begin
  Result := ExpandConstant('{param:DIR|}');
  if (Result = '') and not RegQueryStringValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#MyAppId}_is1', 'Inno Setup: App Path', Result) then
    Result := ExpandConstant('{userpf}\FinalTools');
end;

function ScreenReaderRuns: Boolean;
var
  On: BOOL;
begin
  On := False;
  Result := SystemParametersInfo(SPI_GETSCREENREADER, 0, On, 0) and On;
end;

{ A line in the middle of the screen while finaltools.exe is unpacked and Windows' virus scan reads it, which can take
  seconds for a file it does not know; that program hides it as its window comes up. }
function ShowPreparing: TSetupForm;
var
  Text: TNewStaticText;
  Corners: Integer;
begin
  Result := CreateCustomForm(300, 72, False, False);
  Result.BorderStyle := bsNone;
  Result.Caption := 'FinalTools';
  Result.Position := poScreenCenter;
  Text := TNewStaticText.Create(Result);
  Text.Parent := Result;
  Text.Caption := CustomMessage('Preparing');
  Text.Font.Size := 11;
  if not HighContrastActive then
  begin
    Result.Color := $201C1A;
    Text.StyleElements := [];
    Text.Color := Result.Color;
    Text.Font.Color := $F2F2F2;
  end;
  Text.AutoSize := True;
  Text.Left := (Result.ClientWidth - Text.Width) div 2;
  Text.Top := (Result.ClientHeight - Text.Height) div 2;
  Corners := DWMWCP_ROUND;
  { Refused before Windows 11: its corners stay square. }
  DwmSetWindowAttribute(Result.Handle, DWMWA_WINDOW_CORNER_PREFERENCE, Corners, 4);
  Result.Show;
  Result.Update;
end;

{ FinalTools' own window from start to end; False when it could not be shown, and the wizard is. }
function ShowOwnWindow: Boolean;
var
  Lines: TArrayOfString;
  Request: String;
  Code: Integer;
  Preparing: TSetupForm;
begin
  Result := False;
  Preparing := ShowPreparing;
  AddLine(Lines, 'preparing' + #9 + IntToStr(Preparing.Handle));
  AddLine(Lines, 'setup' + #9 + ExpandConstant('{srcexe}'));
  AddLine(Lines, 'data' + #9 + AddBackslash(DataRootFor(AppFolder)) + 'launcher');
  AddLine(Lines, 'app' + #9 + AppFolder);
  AddLine(Lines, 'dir' + #9 + ExpandConstant('{param:DIR|}'));
  AddLine(Lines, 'version' + #9 + '{#AppVersion}');
  if GetPreviousData('PluginsAsked', '') = '1' then
    AddLine(Lines, 'asked');
  if PluginsGiven then
    AddLine(Lines, 'plugins' + #9 + ExpandConstant('{param:PLUGINS|}'));
  if NoStart then
    AddLine(Lines, 'nostart');
#ifdef TEST
  AddLine(Lines, 'test');
#endif
  try
    ExtractTemporaryFile('finaltools.exe');
    Request := ExpandConstant('{tmp}\setup-ui.txt');
    Result := SaveStringsToUTF8FileWithoutBOM(Request, Lines, False)
      and Exec(ExpandConstant('{tmp}\finaltools.exe'), '--setup-ui "' + Request + '"', '', SW_SHOWNORMAL, ewWaitUntilTerminated, Code) and (Code = 0);
    if not Result then
      Log('the window of FinalTools could not be shown (' + IntToStr(Code) + '); the wizard is');
  except
    Log('the window of FinalTools could not be shown: ' + GetExceptionMessage);
  end;
  Preparing.Free;
end;

{ Setup ends here once the window did everything. }
function InitializeSetup: Boolean;
begin
  Result := True;
  if not WizardSilent and (ExpandConstant('{param:CLASSIC|0}') <> '1') and not ScreenReaderRuns then
    Result := not ShowOwnWindow;
end;

procedure InitializeWizard;
begin
  Updating := FileExists(AddBackslash(WizardDirValue) + 'finaltools.exe');
  AskedBefore := GetPreviousData('PluginsAsked', '') = '1';
  if WizardSilent then
    Exit;
  MakeWelcome;
  MakeKeysPage;
end;

{ What is under the text moves down with it. }
procedure SayFinished;
var
  Text, Key: String;
  I, Was: Integer;
begin
  { The one FinalTools will have. }
  if Clash or NotSaved then Key := Summon.Combo.Items[0] else Key := Summon.Combo.Text;
  Text := FmtMessage(CustomMessage('FinishedKey'), [Key]);
  for I := 0 to PLUGINS - 1 do
    if PluginWanted(I) then
    begin
      Text := Text + CustomMessage('FinishedPlugins');
      Break;
    end;
  Was := WizardForm.FinishedLabel.Height;
  WizardForm.FinishedLabel.Caption := Text + #13#10#13#10 + CustomMessage('FinishedLater');
  WizardForm.FinishedLabel.AdjustHeight;
  WizardForm.IncTopDecHeight(WizardForm.RunList, WizardForm.FinishedLabel.Height - Was);
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if WizardSilent then
    Exit;
  StopLooking;
  if CurPageID = wpWelcome then
  begin
    if Updating then
      WizardForm.NextButton.Caption := CustomMessage('UpdateButton')
    else
      WizardForm.NextButton.Caption := CustomMessage('InstallButton');
  end
  else if CurPageID = KeysPage.ID then
  begin
    Look;
    LookTimer := SetTimer(0, 0, LOOK_MS, CreateCallback(@OnLookTimer));
  end
  else if CurPageID = wpFinished then
    SayFinished;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if WizardSilent or (CurPageID <> KeysPage.ID) then
    Exit;
  NotSaved := not WriteChoices;
  while NotSaved do
    if MsgBox(CustomMessage('NotSaved'), mbError, MB_RETRYCANCEL) = IDRETRY then
      NotSaved := not WriteChoices
    else
      Break;
end;

procedure DeinitializeSetup;
begin
  StopLooking;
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
  notes, the clipboard history and the log); anything the user put beside them stays, and the root goes only when it is empty. }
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
