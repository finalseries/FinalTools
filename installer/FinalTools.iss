; FinalTools installer, for Inno Setup 7 (https://jrsoftware.org/isinfo.php; a build-machine tool, not a dependency).
; Compiled by scripts\release.ps1:
;   ISCC.exe /DAppVersion=<x.y.z> /DExePath=<release finaltools.exe> /DShotPath=<ft-screenshot.exe> /DFilesPath=<ft-files.exe>
;     [/DSetupIcon=<.ico>] [/DSideImages=<.png>[,<.png>]] [/DCornerImages=<.png>[,<.png>]] [/O<output folder>] installer\FinalTools.iss
; What a person sees is FinalTools' own window, in its glass: Setup unpacks finaltools.exe into its temporary folder,
; starts it with --setup-ui (crates\ft-launcher-win\src\app\setup_ui.rs) and waits; that window runs this same Setup
; once more, silently, and Setup tells it how far it is in the file of /TOLD=. The steps: 欢迎 with the plug-ins to
; choose, the progress, 搜索文件 at a first install, 快捷键与默认截图程序 with how each stands, 完成. Nothing has to be chosen. What is chosen goes to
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
  #ifndef FilesPath
    #error FilesPath is not defined: pass /DFilesPath=<path to ft-files.exe>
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
; "Child processes started by Setup or Uninstall inherit the RedirectionGuard mitigation", with PrivilegesRequired=lowest also
; those of [Run] (the RedirectionGuard help topic): FinalTools and all it starts could not go through a junction the person
; made, as Scoop's folders are, until the next sign-in. It guards an elevated Setup; this one never is, and writes only where
; the person can.
RedirectionGuard=no
SetupArchitecture=x64
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename=FinalTools-{#AppVersion}-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern dark
; Higher than the 120,120 of this style: the first page has the languages, the plug-ins and what is said of them.
WizardSizePercent=120,145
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

; [Code] says which one is in use (Language there); the first is Setup's own where it finds none for Windows' language.
[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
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
#ifdef FilesPath
Source: "{#FilesPath}"; DestDir: "{app}"; DestName: "ft-files.exe"; Flags: ignoreversion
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
Root: HKCU; Subkey: "Software\Classes\FinalTools.ScreenClip"; ValueType: string; ValueName: ""; ValueData: "URL:FinalTools {code:Said|ScreenClip}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\FinalTools.ScreenClip"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\FinalTools.ScreenClip\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\finaltools.exe,0"
Root: HKCU; Subkey: "Software\Classes\FinalTools.ScreenClip\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\finaltools.exe"" ""%1"""
Root: HKCU; Subkey: "Software\FinalTools"; Flags: uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\FinalTools\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "FinalTools"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\FinalTools\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "FinalTools {code:Said|ShotName}"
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
en.WelcomeLabel1=Welcome to FinalTools
en.FinishedHeadingLabel=FinalTools Is Installed
zh_cn.WelcomeLabel1=欢迎使用 FinalTools
zh_cn.FinishedHeadingLabel=FinalTools 已安装好

[CustomMessages]
en.WelcomeText=Open apps, find what you copied, take screenshots, and recognize text, all with one shortcut.%nInstalls for the current user only, with no administrator rights needed.
en.UpdateHeading=Update FinalTools
en.UpdateText=This updates FinalTools to {#AppVersion}. Your settings, notes, clipboard history, and extensions are kept.%n%nIf FinalTools is open, it quits first and reopens after the update.
en.InstallButton=&Install
en.UpdateButton=&Update
en.PluginsHeading=Choose Extensions to Install
en.PluginsNote=After FinalTools opens, extensions are downloaded from GitHub and their signatures are verified. You can install or remove them anytime in Settings.
en.PluginHere=%1 (installed)
en.VolumeName=Volume
en.DisplayName=Display Brightness
en.LocalSendName=LocalSend Transfer
en.TinyImgName=TinyImg
en.ImageGenName=AI Images
en.VolumeText=Adjust the volume of playback devices and individual apps
en.DisplayText=Adjust the brightness, refresh rate, and HDR of your displays
en.LocalSendText=Send files to and receive files from other devices on the same local network
en.TinyImgText=Compress images on this PC, without uploading them
en.ImageGenText=Create images from text. Requires a ChatGPT account or an OpenAI API key; prompts are sent to OpenAI
en.FilesCaption=File Search
en.FilesText=Type in the launcher to find the files and folders on this PC. Only names are searched, not what is in the files. The names are kept in an index on this PC and are not uploaded.
en.FilesRange=Where to Search
en.FilesTier=Memory Use
en.FilesPreview=File Preview
en.FilesPreviewText=An extension that shows the selected file beside the results. It reads only that file and uploads nothing. Downloaded after FinalTools opens, and can be removed.
en.KeysCaption=Shortcuts and Default Screenshot App
en.KeysText=Check whether these are ready to use. You can skip any of them and change them later in Settings › Quick Setup.
en.Summon=Launcher shortcut
en.SummonText=Opens the FinalTools launcher
en.Capture=Screenshot shortcut
en.CaptureText=Captures a selected part of the screen
en.NoKey=None
en.KeyFree=✓ Ready to use
en.KeyTaken=● Another app is using this shortcut. Choose another one
en.KeyTakenSnip=● Windows is using this shortcut. To use it, make FinalTools the default screenshot app below
en.KeyTakenSummon=● Another app is using this shortcut. Choose another one, or give FinalTools priority below
en.KeyTakenBack=✓ Another app is using this shortcut. FinalTools will take priority
en.KeySame=● Both shortcuts are the same. Choose another one
en.KeyOwn=● Another FinalTools feature is using this shortcut. Choose another one
en.KeyNone=○ Not set
en.TakeBack=Give FinalTools priority for this shortcut
en.Snip=Default screenshot app in Windows
en.SnipYes=✓ FinalTools is the default
en.SnipNo=○ Another app is the default
en.SnipHow=Windows requires you to make this change yourself. On the page that opens, find MS-SCREENCLIP and change it to FinalTools. The status here updates automatically.
en.SnipButton=Open Windows Settings
en.SnipFailed=Windows Settings couldn’t be opened. Go to Settings › Apps › Default apps.
en.NotSaved=Your choices couldn’t be saved. FinalTools may not be able to write to the data folder. Try again, or cancel and change them later in Settings.
en.FinishedKey=To open FinalTools, press %1.
en.FinishedPlugins= The extensions you chose will be downloaded and installed after FinalTools opens.
en.FinishedLater=You can change the shortcuts, default screenshot app, and extensions anytime in Settings › Quick Setup.
en.Language=Language:

zh_cn.WelcomeText=按一个快捷键，就能打开应用、查找剪贴板历史、截图并识别文字。%n只为当前用户安装，不需要管理员权限。
zh_cn.UpdateHeading=更新 FinalTools
zh_cn.UpdateText=将更新到 {#AppVersion}。你的设置、笔记、剪贴板历史和扩展都会保留。%n%nFinalTools 如果正在运行，会先正常退出，更新后再打开。
zh_cn.InstallButton=安装(&I)
zh_cn.UpdateButton=更新(&U)
zh_cn.PluginsHeading=一起安装扩展
zh_cn.PluginsNote=扩展在 FinalTools 启动后从 GitHub 下载，并校验签名。以后可以随时在设置里安装或移除。
zh_cn.PluginHere=%1（已安装）
zh_cn.VolumeName=音量
zh_cn.DisplayName=显示器亮度
zh_cn.LocalSendName=LocalSend 互传
zh_cn.TinyImgName=TinyImg
zh_cn.ImageGenName=AI 生图
zh_cn.VolumeText=分别调整播放设备和每个应用的音量
zh_cn.DisplayText=调整显示器的亮度、刷新率和 HDR
zh_cn.LocalSendText=和同一个局域网里的手机、平板、电脑互传文件
zh_cn.TinyImgText=在本机压缩图片，不上传
zh_cn.ImageGenText=用文字生成图片，需要 ChatGPT 账号或 OpenAI API 密钥，提示词会发送给 OpenAI
zh_cn.FilesCaption=搜索文件
zh_cn.FilesText=在输入窗直接打字，就能找到这台电脑上的文件和文件夹。只搜索名称，不读取内容；名称保存在这台电脑的索引里，不会上传。
zh_cn.FilesRange=搜索范围
zh_cn.FilesTier=内存档位
zh_cn.FilesPreview=文件预览
zh_cn.FilesPreviewText=在结果旁边显示选中文件的内容，只读取这一个文件，不会上传。这是一个扩展，FinalTools 启动后下载，以后可以移除。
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
zh_cn.FinishedKey=按 %1 打开 FinalTools。
zh_cn.FinishedPlugins=选择的扩展会在启动后自动下载并装好。
zh_cn.FinishedLater=快捷键、默认截图程序和扩展，以后都可以在「设置 › 快速设置」里查看和更改。
zh_cn.Language=语言：

; What Said reads: in both languages, whichever is Setup's own.
LanguageAfter_en=Interface language after setup: %1
LanguageAfter_zh_cn=装好后的界面语言：%1
LanguageAsWindows_en=Interface language after setup: %1 (same as Windows)
LanguageAsWindows_zh_cn=装好后的界面语言：%1（跟随 Windows 的显示语言）
ChineseName_en=Simplified Chinese
ChineseName_zh_cn=简体中文
Preparing_en=Preparing to install FinalTools…
Preparing_zh_cn=正在准备安装 FinalTools…
NotChosen_en=FinalTools is installed, but your choices couldn’t be saved. FinalTools may not be able to write to the data folder.
NotChosen_zh_cn=文件已装好，但选择没有保存，可能是数据文件夹无法写入。
DeleteData_en=Do you also want to delete your FinalTools data, including notes, settings, clipboard history, and logs?%n%nTo keep it, choose No.
DeleteData_zh_cn=是否同时删除 FinalTools 的用户数据（包括笔记、设置、剪贴板历史、日志）？%n%n选择「否」将保留这些数据。
StillRunning_en=To continue, quit FinalTools, then try again.
StillRunning_zh_cn=FinalTools 仍在运行，无法继续。请先退出 FinalTools，再重试。
ScreenClip_en=screenshot
ScreenClip_zh_cn=截图
ShotName_en=Screenshots and Pins
ShotName_zh_cn=截图与贴图
UninstallTitle_en=Uninstall FinalTools
UninstallTitle_zh_cn=卸载 FinalTools
ConfirmUninstall_en=Uninstall FinalTools from this PC?
ConfirmUninstall_zh_cn=要从这台电脑中卸载 FinalTools 吗？
Uninstalling_en=Uninstalling FinalTools…
Uninstalling_zh_cn=正在卸载 FinalTools…
UninstallCancel_en=Cancel
UninstallCancel_zh_cn=取消
Uninstalled_en=FinalTools was uninstalled from this PC.
Uninstalled_zh_cn=FinalTools 已从这台电脑中卸载。
UninstalledMost_en=FinalTools was uninstalled, but some files couldn’t be deleted. You can delete them yourself.
UninstalledMost_zh_cn=FinalTools 已卸载，但有些文件没有删掉，可以手动删除。

[Code]
const
  WM_CLOSE = $0010;
  SYNCHRONIZE = $00100000;
  WAIT_OBJECT_0 = 0;
  MB_ICONERROR = $10;
  MB_ICONQUESTION = $20;
  MB_ICONINFORMATION = $40;
  { How long one FinalTools gets to end after WM_CLOSE: its one close path writes what waits, then exits. }
  CLOSE_WAIT_MS = 10000;
  { At most this many launcher windows are closed; each data folder has one. }
  MAX_LAUNCHERS = 20;
  { STARTUPINFO in 64 bits. }
  STARTUP_INFO_BYTES = 104;
  INFINITE_WAIT = $FFFFFFFF;
  QS_ALLINPUT = $04FF;
  PM_REMOVE = 1;
  CREATE_SUSPENDED = 4;
  FILE_TYPE_DISK = 1;
  FILE_SHARE_ALL = 7;
  OPEN_EXISTING = 3;
  GENERIC_WRITE = $40000000;
  ERROR_SHARING_VIOLATION = 32;
  ERROR_LOCK_VIOLATION = 33;
  FILE_FLAG_BACKUP_SEMANTICS = $02000000;
  MAX_PATH_CHARS = 2048;

type
  { STARTUPINFO, PROCESS_INFORMATION and MSG in 64 bits, as the numbers of eight bytes they are made of. }
  TStartupInfo = array [0..12] of NativeUInt;
  TProcessInfo = array [0..2] of NativeUInt;
  TWaitingMessage = array [0..5] of NativeUInt;

function GetWindowThreadProcessId(Wnd: HWND; var ProcessId: DWORD): DWORD;
  external 'GetWindowThreadProcessId@user32.dll stdcall';
function OpenProcess(DesiredAccess: DWORD; InheritHandle: Integer; ProcessId: DWORD): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Milliseconds: DWORD): DWORD;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Integer;
  external 'CloseHandle@kernel32.dll stdcall';
procedure ExitProcess(Code: UINT);
  external 'ExitProcess@kernel32.dll stdcall';
function GetExitCodeProcess(Handle: THandle; var Code: DWORD): BOOL;
  external 'GetExitCodeProcess@kernel32.dll stdcall';
function CreateProcess(Exe, CommandLine: String; ProcessSecurity, ThreadSecurity: NativeUInt; InheritHandles: BOOL; Flags: DWORD;
  Environment, Folder: NativeUInt; var Startup: TStartupInfo; var Made: TProcessInfo): BOOL;
  external 'CreateProcessW@kernel32.dll stdcall';
function ResumeThread(Handle: THandle): DWORD;
  external 'ResumeThread@kernel32.dll stdcall';
function GetFileType(Handle: THandle): DWORD;
  external 'GetFileType@kernel32.dll stdcall';
function CreateFile(Name: String; Access, Share: DWORD; Security: NativeUInt; How, Flags: DWORD; Template: NativeUInt): THandle;
  external 'CreateFileW@kernel32.dll stdcall';
function GetFinalPathNameByHandle(Handle: THandle; Path: String; Size, Flags: DWORD): DWORD;
  external 'GetFinalPathNameByHandleW@kernel32.dll stdcall';
function MsgWaitForMultipleObjects(Count: DWORD; var Handle: NativeUInt; All: BOOL; Milliseconds, Mask: DWORD): DWORD;
  external 'MsgWaitForMultipleObjects@user32.dll stdcall';
function PeekMessage(var Message: TWaitingMessage; Wnd: HWND; First, Last, Remove: UINT): BOOL;
  external 'PeekMessageW@user32.dll stdcall';
function DispatchMessage(var Message: TWaitingMessage): NativeInt;
  external 'DispatchMessageW@user32.dll stdcall';
function MessageBox(Wnd: HWND; Text, Caption: String; Flags: UINT): Integer;
  external 'MessageBoxW@user32.dll stdcall';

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

{ Where FinalTools is installed, or will be, before the wizard is there to ask. }
function AppFolder: String;
begin
  Result := ExpandConstant('{param:DIR|}');
  if (Result = '') and not RegQueryStringValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#MyAppId}_is1', 'Inno Setup: App Path', Result) then
    Result := ExpandConstant('{userpf}\FinalTools');
end;

{ The languages of [Languages] by their names there, and by those of 04's 界面语言 and of the file of choices. }
const
  ENGLISH = 'en';
  CHINESE = 'zh_cn';
  ENGLISH_SET = 'en';
  CHINESE_SET = 'zh-CN';
  LANG_CHINESE = $04;
  MAX_CHOICES_BYTES = 4096;
  { app\setup.rs's STARTUP_SET: the file that is there once 开机启动 has been switched on by itself. }
  STARTUP_SET = 'startup-set';
  { Three of app\setup.rs: the file that is there once FinalTools has looked for a version with only Chinese, the first
    version with more, and the upper half of the FILETIME just before that one was published. }
  LANGUAGE_KEPT = 'language-kept';
  FIRST_WITH_LANGUAGES = 12;
  LANGUAGES_SINCE = 31299126;

var
  LanguageInUse, LanguageFound: String;
  { LanguageFound is only what Windows shows. }
  LanguageOfWindows: Boolean;

{ The text of `language` in `data`, as FinalTools reads preferences.json; '' where there is none. It goes through the
  bytes: what this looks for has only ASCII letters, however they are written, and every quotation mark is one byte. }
function LanguageIn(const Json: AnsiString): String;
var
  At, Last, Depth: Integer;
  Name, Word: String;
  InData: Boolean;
begin
  At := 1;
  Last := Length(Json);
  while At <= Last do
  begin
    case Json[At] of
      '{', '[':
        begin
          Depth := Depth + 1;
          if Depth = 2 then
            InData := (Json[At] = '{') and (Name = 'data');
        end;
      '}', ']':
        begin
          if Depth = 2 then
            InData := False;
          Depth := Depth - 1;
        end;
      '"':
        begin
          Word := '';
          At := At + 1;
          while (At <= Last) and (Json[At] <> '"') do
          begin
            if Json[At] <> '\' then
              Word := Word + Chr(Ord(Json[At]))
            else
            begin
              At := At + 1;
              if (At + 4 <= Last) and (Json[At] = 'u') then
              begin
                Word := Word + Chr(StrToIntDef('$' + String(Copy(Json, At + 1, 4)), 0));
                At := At + 4;
              end
              else
                { None of the others stands for a letter. }
                Word := Word + '\';
            end;
            At := At + 1;
          end;
          { A name has a colon after it, a text has none. }
          while (At < Last) and (Ord(Json[At + 1]) <= 32) do
            At := At + 1;
          if (At < Last) and (Json[At + 1] = ':') then
            Name := Word
          else if InData and (Depth = 2) and (Name = 'language') then
            Result := Word;
        end;
    end;
    At := At + 1;
  end;
end;

{ The lines of a setup-choices.txt; none of one longer than FinalTools reads (MAX_BYTES in app\setup.rs). False where it
  cannot be read. }
function ChoiceLines(const Name: String; var Lines: TArrayOfString): Boolean;
var
  Size: Integer;
begin
  Result := FileSize(Name, Size);
  SetArrayLength(Lines, 0);
  if Result and (Size <= MAX_CHOICES_BYTES) then
    Result := LoadStringsFromFile(Name, Lines);
end;

{ The language Windows shows itself in; to the test variant /WINDOWS= says which. }
function WindowsLanguage: Integer;
begin
  Result := GetUILanguage;
#ifdef TEST
  Result := StrToIntDef(ExpandConstant('{param:WINDOWS|}'), Result);
#endif
end;

{ Whether that log names a version of FinalTools that had only Chinese. FinalTools may have it open. }
function LogOfOnlyChinese(const Name: String): Boolean;
var
  Read: AnsiString;
  Minor: Integer;
begin
  Result := False;
  if FileExists(Name) and LoadStringFromLockedFile(Name, Read) then
    for Minor := 0 to FIRST_WITH_LANGUAGES - 1 do
      Result := Result or (Pos('update: version 0.' + IntToStr(Minor) + '.', Read) > 0);
end;

{ Whether FinalTools is still to keep the Chinese of such a version, as only_chinese_before in app\setup.rs finds it: the
  data folder is older than the first version with more, or a log names an earlier one. }
function OnlyChineseBefore(const Folder: String): Boolean;
var
  Found: TFindRec;
begin
  Result := False;
  if FileExists(Folder + LANGUAGE_KEPT) then
    Exit;
  if FindFirst(RemoveBackslash(Folder), Found) then
  begin
    Result := Found.CreationTime.dwHighDateTime < LANGUAGES_SINCE;
    FindClose(Found);
  end;
  Result := Result or LogOfOnlyChinese(Folder + 'launcher.log') or LogOfOnlyChinese(Folder + 'launcher.log.1');
end;

{ The language FinalTools has, or will have at its next start (04's REQ-442): chosen at an earlier install and not taken
  over yet, or set in its settings, where the text stands as it is written there, or kept from a version that had only
  Chinese; else, as for 跟随系统, Chinese on a Windows shown in Chinese of either script, and English on any other. }
function LanguageSet: String;
var
  Folder, Named: String;
  Read: AnsiString;
  Lines: TArrayOfString;
  I: Integer;
begin
  Result := LanguageFound;
  if Result <> '' then
    Exit;
  if IsUninstaller then
    Folder := DataRootFor(ExpandConstant('{app}'))
  else
    Folder := DataRootFor(AppFolder);
  Folder := AddBackslash(Folder) + 'launcher\';
  if ChoiceLines(Folder + 'setup-choices.txt', Lines) then
    for I := 0 to GetArrayLength(Lines) - 1 do
      if Trim(Lines[I]) = 'language' + #9 + ENGLISH_SET then
        Result := ENGLISH
      else if Trim(Lines[I]) = 'language' + #9 + CHINESE_SET then
        Result := CHINESE;
  if (Result = '') and LoadStringFromFile(Folder + 'preferences.json', Read) then
  begin
    Named := LanguageIn(Read);
    if Named = ENGLISH_SET then
      Result := ENGLISH
    else if Named = CHINESE_SET then
      Result := CHINESE;
  end;
  if (Result = '') and OnlyChineseBefore(Folder) then
    Result := CHINESE;
  if Result = '' then
  begin
    LanguageOfWindows := True;
    if WindowsLanguage and $3FF = LANG_CHINESE then Result := CHINESE else Result := ENGLISH;
  end;
  LanguageFound := Result;
end;

{ The language spoken here: that of /LANG=, which FinalTools' own window and the wizard's choice give, else the one set. }
function Language: String;
begin
  Result := LanguageInUse;
  if Result <> '' then
    Exit;
  Result := Lowercase(ExpandConstant('{param:LANG|}'));
  if (Result <> ENGLISH) and (Result <> CHINESE) then
    Result := LanguageSet;
  LanguageInUse := Result;
end;

function SetName(const Language: String): String;
begin
  if Language = ENGLISH then Result := ENGLISH_SET else Result := CHINESE_SET;
end;

{ A text that is there in both languages: for where Setup's own language may be another, as in a silent run, before the
  wizard and in the uninstaller, which keeps the language it was installed in. }
function Said(Name: String): String;
begin
  Result := CustomMessage(Name + '_' + Language);
end;

function DataRoot: String;
begin
  { The wizard asks before the constant is there. }
  if IsUninstaller then
    Result := DataRootFor(ExpandConstant('{app}'))
  else
    Result := DataRootFor(WizardDirValue);
end;

{ This Setup or uninstaller started once more in place of this one, without what it was given in LeaveOut and with More.
  This one waits for it out of sight and ends as it did: whoever started this one learns when it is over, and how. Comes
  back only where the other could not be started. LetGo is a file of this one that the other needs for itself, or 0.
  Setup's own Exec refuses to start the Setup it is called from. This one still has the file of its /LOG= open, and a Setup
  that cannot write its log ends: the other gets a new file beside it. }
procedure GoOnAs(const Exe, LeaveOut, More: String; LetGo: THandle);
var
  Params, Param, LogFile: String;
  I, Again: Integer;
  Code: DWORD;
  Startup: TStartupInfo;
  Made: TProcessInfo;
  Message: TWaitingMessage;
begin
  for I := 1 to ParamCount do
  begin
    Param := ParamStr(I);
    if Pos('/log=', Lowercase(Param)) = 1 then
    begin
      LogFile := Copy(Param, 6, Length(Param));
      Again := 2;
      while FileExists(ChangeFileExt(LogFile, '') + '-' + IntToStr(Again) + ExtractFileExt(LogFile)) do
        Again := Again + 1;
      Param := '/LOG=' + ChangeFileExt(LogFile, '') + '-' + IntToStr(Again) + ExtractFileExt(LogFile);
    end;
    if Pos(Lowercase(Copy(Param, 1, Pos('=', Param))), LeaveOut) = 0 then
      Params := Params + AddQuotes(Param) + ' ';
  end;
  Startup[0] := STARTUP_INFO_BYTES;
  if not CreateProcess(Exe, AddQuotes(Exe) + ' ' + Params + More, 0, 0, False, CREATE_SUSPENDED, 0, 0, Startup, Made) then
  begin
    Log('could not be started once more: ' + SysErrorMessage(DLLGetLastError));
    Exit;
  end;
  if LetGo <> 0 then
    CloseHandle(LetGo);
  ResumeThread(Made[1]);
  CloseHandle(Made[1]);
  { Windows are kept answering meanwhile. }
  while MsgWaitForMultipleObjects(1, Made[0], False, INFINITE_WAIT, QS_ALLINPUT) = 1 do
    while PeekMessage(Message, 0, 0, 0, PM_REMOVE) do
      DispatchMessage(Message);
  if not GetExitCodeProcess(Made[0], Code) then
    Code := 1;
  { Neither Setup nor the uninstaller has a way of its own to end with a code this early. Its loader, or the uninstaller's
    first part, takes the rest away. }
  DelTree(ExpandConstant('{tmp}'), True, True, True);
  ExitProcess(Code);
end;

{ The uninstaller keeps the language FinalTools was installed in. Where the one set since is another, it asks here, and
  runs once more with its own questions left out: /SILENT, and /ASKED=1 for those below. }
function AskedInOther: Boolean;
begin
  Result := IsUninstaller and (ExpandConstant('{param:ASKED|0}') = '1');
end;

function SayInOther(const Name: String; Flags: UINT): Integer;
begin
  Result := MessageBox(0, Said(Name), Said('UninstallTitle'), Flags or MB_SETFOREGROUND);
end;

{ One line for the window that runs this Setup silently (/TOLD=<file>): a word, a tab, what it is about. While that window
  reads the file it cannot be written, for a moment: without another try the line would be lost, and without the one that
  says where the program is, the window says that the installation did not complete. A file that cannot be written for
  another reason is not waited for. Inno Setup does not say why a line could not be written, so the file is looked at
  after it: `Free` counts how often it could be opened by then. That happens now and then when the window has just read
  it, and each time when the drive is full. }
function IsRead(const FileName: String; var Free: Integer): Boolean;
var
  Handle: THandle;
  Code: Integer;
begin
  Handle := CreateFile(FileName, GENERIC_WRITE, FILE_SHARE_ALL, 0, OPEN_EXISTING, 0, 0);
  Code := DLLGetLastError;
  if Handle <> THandle(-1) then
  begin
    CloseHandle(Handle);
    Free := Free + 1;
    Result := Free < 10;
  end
  else
    Result := (Code = ERROR_SHARING_VIOLATION) or (Code = ERROR_LOCK_VIOLATION);
end;

procedure Tell(const Name, Value: String);
var
  Line: TArrayOfString;
  Tries, Free: Integer;
begin
  Free := 0;
  if ExpandConstant('{param:TOLD|}') = '' then
    Exit;
  SetArrayLength(Line, 1);
  Line[0] := Name + #9 + Value;
  for Tries := 1 to 100 do
  begin
    if SaveStringsToUTF8FileWithoutBOM(ExpandConstant('{param:TOLD|}'), Line, True) then
      Exit;
    if not IsRead(ExpandConstant('{param:TOLD|}'), Free) then
      Break;
    Sleep(5);
  end;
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
  Tell('failed', Said('StillRunning'));
  if AskedInOther then
    SayInOther('StillRunning', MB_OK or MB_ICONERROR)
  else
    SuppressibleMsgBox(Said('StillRunning'), mbCriticalError, MB_OK, IDOK);
  Abort;
end;

{ The plug-ins with something to say before they go say it while everything is still there (finaltools.exe
  --before-uninstall): one that runs is closed by the person, one that asks has its own window. Where the person would rather
  stay, nothing is uninstalled. A silent run asks nobody, and what the plug-ins keep stays. A FinalTools that cannot be started
  for this is no reason not to uninstall it. }
procedure HearPluginsOrStop;
var
  Code: Integer;
  Asks: Boolean;
begin
  Asks := AskedInOther or not UninstallSilent;
#ifdef TEST
  Asks := Asks or (ExpandConstant('{param:HEARPLUGINS|0}') = '1');
#endif
  if not Asks then
    Exit;
  if not Exec(ExpandConstant('{app}\finaltools.exe'), '--before-uninstall --data-dir ' + AddQuotes(AddBackslash(DataRoot) + 'launcher'), '', SW_SHOWNORMAL, ewWaitUntilTerminated, Code) then
    Log('the plug-ins could not be heard: ' + SysErrorMessage(Code))
  else if Code = 1 then
  begin
    Log('a plug-in is to stay; nothing is uninstalled');
    Abort;
  end
  else
    Log('the plug-ins were heard: ' + IntToStr(Code));
end;

{ Where What starts in S, in characters, 0 for nowhere. Pos with one character written out in the call counts the bytes
  of the system's code page instead, which are two for each Chinese character on a Chinese Windows. }
function PlaceOf(const What, S: String): Integer;
begin
  Result := Pos(What, S);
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
    P := PlaceOf('"', S);
    if P > 0 then
      S := Copy(S, 1, P - 1);
  end
  else
  begin
    P := PlaceOf(' ', S);
    if P > 0 then
      S := Copy(S, 1, P - 1);
  end;
  Result := S;
end;

{ 04's 开机启动 entry is removed only when it starts the copy being uninstalled; one that names another copy is kept. With
  it goes the mark that it was switched on once, so a later install on data that was kept switches it on again; where the
  person had switched it off there is no entry, the mark stays, and so does off. }
procedure RemoveOwnStartupEntry;
var
  Command: String;
begin
  if RegQueryStringValue(HKEY_CURRENT_USER, '{#RunKey}', 'FinalTools', Command) then
  begin
    if SameText(ExeOfCommand(Command), ExpandConstant('{app}\finaltools.exe')) then
    begin
      if RegDeleteValue(HKEY_CURRENT_USER, '{#RunKey}', 'FinalTools') then
      begin
        Log('startup entry removed');
        DeleteFile(DataRoot + '\launcher\' + STARTUP_SET);
      end
      else
        Log('startup entry could not be removed');
    end
    else
      Log('startup entry starts another copy; kept');
  end;
end;

{ ------------------------------------------------------------------------------------------------------ the wizard }

const
  PLUGINS = 5;
  { How many of them, from the first on, a first install has checked. }
  PLUGINS_CHOSEN = 4;
  { 文件预览 is chosen with the file search: its id, and the line for whoever does not want it. }
  PREVIEW = 'preview';
  NO_PREVIEW = 'no_preview';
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
  { The first page's choice of language. }
  LanguageText: TNewStaticText;
  LanguageBox: TNewComboBox;
  { The person was asked about the plug-ins here before: what is not there now they do not want. }
  AskedBefore: Boolean;
  PluginBoxes: array of TNewCheckBox;
  { 搜索文件, asked at a first install. }
  FilesPage: TWizardPage;
  RangeBox, TierBox: TNewComboBox;
  RangeText, TierHeading, TierText, PreviewText, FilesNote: TNewStaticText;
  { 文件预览, which goes with the file search (14's REQ-1443), and whether it was checked before nothing was searched. }
  PreviewBox: TNewCheckBox;
  PreviewWas: Boolean;
  { What finaltools.exe --setup-files said, a line for each choice; none where nothing is asked. }
  FilesLines: TArrayOfString;
  { What the boxes hold, by the names of setup-choices.txt, and the tier recommended. }
  RangeNames, TierNames: array of String;
  BestTier: String;
  { The person went on from that page: what it shows is chosen. }
  FilesTaken: Boolean;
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
    0: Result := CustomMessage('VolumeName');
    1: Result := CustomMessage('DisplayName');
    2: Result := CustomMessage('LocalSendName');
    3: Result := CustomMessage('TinyImgName');
  else
    Result := CustomMessage('ImageGenName');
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

{ Whether an earlier install left this choice, a line without the white space around it, and FinalTools
  has not taken it over yet. }
function ChoiceLeft(const Choice: String): Boolean;
var
  Lines: TArrayOfString;
  I: Integer;
begin
  Result := False;
  if ChoiceLines(ChoicesFile, Lines) then
    for I := 0 to GetArrayLength(Lines) - 1 do
      Result := Result or (Trim(Lines[I]) = Choice);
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

{ The language the first wizard of this run came up in: only another one is a choice of the person's. }
function LanguageShown: String;
begin
  Result := Lowercase(ExpandConstant('{param:SHOWN|}'));
  if Result = '' then
    Result := Language;
end;

{ The wizard in this language in place of this Setup. What Setup's loader adds for the Setup it starts is not passed on. }
procedure GoOnInClassic(const Language, More: String);
begin
  GoOnAs(ExpandConstant('{srcexe}'), '/sl5=/lang=/classic=/plugins=/shown=', '/CLASSIC=1 /LANG=' + Language + ' /SHOWN=' + LanguageShown + ' ' + More, 0);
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

{ The wizard in the other language, with the plug-ins as they are checked, in place of this one: what Setup says itself
  has the language it was started in. }
procedure LanguageChosen(Sender: TObject);
var
  Wanted, Ids: String;
  I: Integer;
begin
  if LanguageBox.ItemIndex = 0 then Wanted := CHINESE else Wanted := ENGLISH;
  if Wanted = Language then
    Exit;
  for I := 0 to PLUGINS - 1 do
    if PluginBoxes[I].Checked and PluginBoxes[I].Enabled then
      Ids := Ids + ',' + PluginId(I);
  WizardForm.Hide;
  GoOnInClassic(Wanted, '/PLUGINS=' + Copy(Ids, 2, Length(Ids)));
  WizardForm.Show;
  if Language = CHINESE then
    LanguageBox.ItemIndex := 0
  else
    LanguageBox.ItemIndex := 1;
end;

{ In the line of the buttons, each language by its own name. }
procedure MakeLanguage;
begin
  LanguageText := NewText(WizardForm, CustomMessage('Language'), ScaleX(20), 0, ScaleX(80));
  LanguageText.AutoSize := True;
  LanguageBox := TNewComboBox.Create(WizardForm);
  LanguageBox.Parent := WizardForm;
  LanguageBox.Style := csDropDownList;
  LanguageBox.SetBounds(LanguageText.Left + LanguageText.Width + ScaleX(8), WizardForm.CancelButton.Top, ScaleX(110), LanguageBox.Height);
  LanguageText.Top := LanguageBox.Top + (LanguageBox.Height - LanguageText.Height) div 2;
  LanguageText.Anchors := [akLeft, akBottom];
  LanguageBox.Anchors := [akLeft, akBottom];
  LanguageBox.Items.Add('简体中文');
  LanguageBox.Items.Add('English');
  if Language = CHINESE then LanguageBox.ItemIndex := 0 else LanguageBox.ItemIndex := 1;
  LanguageBox.OnChange := @LanguageChosen;
end;

{ Which language FinalTools will have, in that one of the two: the one changed to here, else what it has left alone. }
function LanguageAfter(const Speaks: String): String;
var
  Name, After: String;
begin
  Name := 'LanguageAfter_';
  After := LanguageSet;
  if Language <> LanguageShown then
    After := Language
  else if LanguageOfWindows then
    Name := 'LanguageAsWindows_';
  if After = ENGLISH then After := 'English' else After := CustomMessage('ChineseName_' + Speaks);
  Result := FmtMessage(CustomMessage(Name + Speaks), [After]);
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
  Text := NewText(Page, LanguageAfter(CHINESE) + #13#10 + LanguageAfter(ENGLISH), Left, Below(WizardForm.WelcomeLabel2, 6), Width);
  Tint(Text, 2);
  Heading := NewText(Page, CustomMessage('PluginsHeading'), Left, Below(Text, 8), Width);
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

{ Part N of a line, from 0 on; its parts have a tab between them. }
function PartOf(Line: String; N: Integer): String;
var
  P: Integer;
begin
  repeat
    P := PlaceOf(#9, Line);
    if P = 0 then
      P := Length(Line) + 1;
    Result := Copy(Line, 1, P - 1);
    Delete(Line, 1, P);
    N := N - 1;
  until N < 0;
end;

function RangeChosen: String;
begin
  if RangeBox.ItemIndex < 0 then Result := '' else Result := RangeNames[RangeBox.ItemIndex];
end;

{ Of 不搜索文件, which has no tiers, the one recommended. }
function TierChosen: String;
begin
  if TierBox.ItemIndex < 0 then Result := BestTier else Result := TierNames[TierBox.ItemIndex];
end;

{ What the two choices mean, each under its box, and the tiers only while something is searched, as 文件预览 can be
  checked only then. That it can be changed later is said either way. }
procedure SayFiles;
var
  I, Y: Integer;
  Line: String;
  Searches: Boolean;
begin
  Searches := TierBox.Items.Count > 0;
  for I := 0 to GetArrayLength(FilesLines) - 1 do
  begin
    Line := FilesLines[I];
    if (PartOf(Line, 0) = 'range') and (PartOf(Line, 1) = RangeChosen) then
      RangeText.Caption := PartOf(Line, 3);
    if (PartOf(Line, 0) = 'tier') and (PartOf(Line, 1) = RangeChosen) and (PartOf(Line, 2) = TierChosen) then
      TierText.Caption := PartOf(Line, 4);
    if (Searches and (PartOf(Line, 0) = 'note')) or (not Searches and (PartOf(Line, 0) = 'later')) then
      FilesNote.Caption := PartOf(Line, 1);
  end;
  RangeText.AdjustHeight;
  TierHeading.Top := Below(RangeText, 16);
  TierBox.Top := Below(TierHeading, 4);
  TierText.Top := Below(TierBox, 6);
  TierText.AdjustHeight;
  if Searches then Y := Below(TierText, 12) else Y := Below(RangeText, 12);
  PreviewBox.Top := Y;
  PreviewText.Top := Below(PreviewBox, 0);
  FilesNote.Top := Below(PreviewText, 12);
  FilesNote.AdjustHeight;
  if Searches and not PreviewBox.Enabled then
    PreviewBox.Checked := PreviewWas
  else if not Searches and PreviewBox.Enabled then
  begin
    PreviewWas := PreviewBox.Checked;
    PreviewBox.Checked := False;
  end;
  PreviewBox.Enabled := Searches;
  TierHeading.Visible := Searches;
  TierBox.Visible := Searches;
  TierText.Visible := Searches;
end;

procedure TierBoxChosen(Sender: TObject);
begin
  SayFiles;
end;

{ The tiers with what each takes while the range is chosen; the one that was chosen stays. }
procedure RangeBoxChosen(Sender: TObject);
var
  I, N: Integer;
  Line, Was: String;
begin
  Was := TierChosen;
  TierBox.Items.Clear;
  SetArrayLength(TierNames, 0);
  for I := 0 to GetArrayLength(FilesLines) - 1 do
  begin
    Line := FilesLines[I];
    if (PartOf(Line, 0) <> 'tier') or (PartOf(Line, 1) <> RangeChosen) then
      Continue;
    N := GetArrayLength(TierNames);
    SetArrayLength(TierNames, N + 1);
    TierNames[N] := PartOf(Line, 2);
    TierBox.Items.Add(PartOf(Line, 3));
    if TierNames[N] = Was then
      TierBox.ItemIndex := N;
  end;
  { Kept while nothing is searched, for the way back. }
  if TierBox.Items.Count = 0 then
    BestTier := Was;
  SayFiles;
end;

function NewFilesBox(Y: Integer): TNewComboBox;
begin
  Result := TNewComboBox.Create(WizardForm);
  Result.Parent := FilesPage.Surface;
  Result.Style := csDropDownList;
  Result.SetBounds(0, Y, ScaleX(260), Result.Height);
end;

procedure MakeFilesPage;
var
  Heading: TNewStaticText;
begin
  FilesPage := CreateCustomPage(wpInfoAfter, CustomMessage('FilesCaption'), CustomMessage('FilesText'));
  { Each box right after its heading, which a screen reader names it by. }
  Heading := NewText(FilesPage.Surface, CustomMessage('FilesRange'), 0, 0, FilesPage.SurfaceWidth);
  Heading.Font.Style := [fsBold];
  Heading.AdjustHeight;
  RangeBox := NewFilesBox(Below(Heading, 4));
  RangeBox.OnChange := @RangeBoxChosen;
  RangeText := NewText(FilesPage.Surface, '', 0, Below(RangeBox, 6), FilesPage.SurfaceWidth);
  TierHeading := NewText(FilesPage.Surface, CustomMessage('FilesTier'), 0, 0, FilesPage.SurfaceWidth);
  TierHeading.Font.Style := [fsBold];
  TierHeading.AdjustHeight;
  TierBox := NewFilesBox(0);
  TierBox.OnChange := @TierBoxChosen;
  TierText := NewText(FilesPage.Surface, '', 0, 0, FilesPage.SurfaceWidth);
  PreviewBox := TNewCheckBox.Create(WizardForm);
  PreviewBox.Parent := FilesPage.Surface;
  PreviewBox.SetBounds(0, 0, FilesPage.SurfaceWidth, ScaleY(20));
  PreviewBox.Caption := CustomMessage('FilesPreview');
  PreviewBox.Checked := True;
  PreviewText := NewText(FilesPage.Surface, CustomMessage('FilesPreviewText'), ScaleX(18), 0, FilesPage.SurfaceWidth - ScaleX(18));
  Tint(PreviewText, 2);
  FilesNote := NewText(FilesPage.Surface, '', 0, 0, FilesPage.SurfaceWidth);
  Tint(FilesNote, 2);
end;

{ What can be chosen of the file search, with what suits this computer, as the installed program says; where it says
  nothing the page is left out, and FinalTools asks at its next start. An update asks nothing here. }
procedure ReadFiles;
var
  OutFile, Line, BestRange: String;
  Code, I, N: Integer;
begin
  if Updating then
    Exit;
  OutFile := ExpandConstant('{tmp}\files.txt');
  if not Exec(ExpandConstant('{app}\finaltools.exe'), '--data-dir "' + DataFolder + '" --setup-files "' + OutFile + '" ' + SetName(Language), '', SW_HIDE, ewWaitUntilTerminated, Code)
    or (Code <> 0) or not LoadStringsFromFile(OutFile, FilesLines) then
  begin
    Log('what can be chosen of the file search could not be asked for');
    SetArrayLength(FilesLines, 0);
  end;
  for I := 0 to GetArrayLength(FilesLines) - 1 do
  begin
    Line := FilesLines[I];
    case PartOf(Line, 0) of
      'range':
        begin
          N := GetArrayLength(RangeNames);
          SetArrayLength(RangeNames, N + 1);
          RangeNames[N] := PartOf(Line, 1);
          RangeBox.Items.Add(PartOf(Line, 2));
        end;
      'best': begin BestRange := PartOf(Line, 1); BestTier := PartOf(Line, 2); end;
    end;
  end;
  for I := 0 to GetArrayLength(RangeNames) - 1 do
    if RangeNames[I] = BestRange then
      RangeBox.ItemIndex := I;
  if RangeBox.ItemIndex >= 0 then
    RangeBoxChosen(nil);
end;

procedure MakeKeysPage;
var
  Under: TNewStaticText;
  Button: TNewButton;
  Y: Integer;
begin
  KeysPage := CreateCustomPage(FilesPage.ID, CustomMessage('KeysCaption'), CustomMessage('KeysText'));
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
  Result := not FileExists(ChoicesFile) or ChoiceLines(ChoicesFile, Was);
  for I := 0 to GetArrayLength(Was) - 1 do
  begin
    Was[I] := Trim(Was[I]);
    if ((Pos('summon' + #9, Was[I]) = 1) and not Summon.Touched)
      or ((Pos('capture' + #9, Was[I]) = 1) and not Capture.Touched)
      or ((Was[I] = 'take_back') and not TakeBackTouched) then
      AddLine(Lines, Was[I]);
  end;
end;

{ The file search and 文件预览 chosen at an earlier install that FinalTools has not taken over yet: /PLUGINS= is not about
  that one. False as with KeepHotkeys. }
function KeepFiles(var Lines: TArrayOfString): Boolean;
var
  Was: TArrayOfString;
  I: Integer;
begin
  Result := not FileExists(ChoicesFile) or ChoiceLines(ChoicesFile, Was);
  for I := 0 to GetArrayLength(Was) - 1 do
  begin
    Was[I] := Trim(Was[I]);
    if (Pos('files' + #9, Was[I]) = 1) or (Was[I] = 'plugin' + #9 + PREVIEW) or (Was[I] = NO_PREVIEW) then
      AddLine(Lines, Was[I]);
  end;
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
  { A silent run changes no language; one that waits goes on waiting. }
  if not WizardSilent and (Language <> LanguageShown) then
    AddLine(Lines, 'language' + #9 + SetName(Language))
  else if ChoiceLeft('language' + #9 + SetName(LanguageSet)) then
    AddLine(Lines, 'language' + #9 + SetName(LanguageSet));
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
  if FilesTaken then
  begin
    AddLine(Lines, 'files' + #9 + RangeChosen + #9 + TierChosen);
    if PreviewBox.Checked then AddLine(Lines, 'plugin' + #9 + PREVIEW) else AddLine(Lines, NO_PREVIEW);
  end
  else if not KeepFiles(Lines) then
    Result := False;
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
        begin
          ReadFiles;
          ReadKeys;
        end;
        NotSaved := not WriteChoices;
        { With pages, the person is asked as the page is left. }
        if WizardSilent and NotSaved then
          Tell('failed', Said('NotChosen'));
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
  Text.Caption := Said('Preparing');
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

{ Setup ends here once the window did everything, or the wizard in the language in use did. }
function InitializeSetup: Boolean;
var
  Given: String;
begin
  Result := True;
  if not WizardSilent and (ExpandConstant('{param:CLASSIC|0}') <> '1') and not ScreenReaderRuns then
    Result := not ShowOwnWindow;
  if Result and not WizardSilent and (Language <> ActiveLanguage) then
  begin
    if PluginsGiven then
      Given := AddQuotes('/PLUGINS=' + ExpandConstant('{param:PLUGINS|}'));
    GoOnInClassic(Language, Given);
  end;
end;

procedure InitializeWizard;
begin
  Updating := FileExists(AddBackslash(WizardDirValue) + 'finaltools.exe');
  AskedBefore := GetPreviousData('PluginsAsked', '') = '1';
  if WizardSilent then
    Exit;
  MakeWelcome;
  MakeLanguage;
  MakeFilesPage;
  MakeKeysPage;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := not WizardSilent and (PageID = FilesPage.ID) and (GetArrayLength(RangeNames) = 0);
end;

{ What is under the text moves down with it. }
procedure SayFinished;
var
  Text, Key: String;
  I, Was: Integer;
  Fetches: Boolean;
begin
  { The one FinalTools will have. }
  if Clash or NotSaved then Key := Summon.Combo.Items[0] else Key := Summon.Combo.Text;
  Text := FmtMessage(CustomMessage('FinishedKey'), [Key]);
  Fetches := FilesTaken and PreviewBox.Checked;
  for I := 0 to PLUGINS - 1 do
    Fetches := Fetches or PluginWanted(I);
  if Fetches then
    Text := Text + CustomMessage('FinishedPlugins');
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
  LanguageText.Visible := CurPageID = wpWelcome;
  LanguageBox.Visible := CurPageID = wpWelcome;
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
  if WizardSilent then
    Exit;
  if CurPageID = FilesPage.ID then
    FilesTaken := True;
  if CurPageID <> KeysPage.ID then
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
  else if AskedInOther then
    Result := SayInOther('DeleteData', MB_YESNO or MB_ICONQUESTION or MB_DEFBUTTON2) = IDYES
  else if UninstallSilent then
    Result := False
  else
    Result := MsgBox(Said('DeleteData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
end;

{ The path of an open file or folder as the disk has it, in small letters; '' where there is none. }
function PathOf(Handle: THandle): String;
var
  Size: DWORD;
begin
  SetLength(Result, MAX_PATH_CHARS);
  Size := GetFinalPathNameByHandle(Handle, Result, MAX_PATH_CHARS, 0);
  if Size >= MAX_PATH_CHARS then
    Size := 0;
  Result := Lowercase(Copy(Result, 1, Size));
end;

{ The list of what was installed, which the uninstaller keeps open for itself from its start on; 0 where it is not found. }
function InstalledList: THandle;
var
  Handle: Integer;
  Folder: THandle;
  Name: String;
begin
  Result := 0;
  { The list itself cannot be opened again: its folder says where it is. }
  Folder := CreateFile(ExtractFileDir(ExpandConstant('{uninstallexe}')), 0, FILE_SHARE_ALL, 0, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, 0);
  Name := PathOf(Folder);
  CloseHandle(Folder);
  if Name = '' then
    Exit;
  Name := AddBackslash(Name) + Lowercase(ChangeFileExt(ExtractFileName(ExpandConstant('{uninstallexe}')), '.dat'));
  { Handles are multiples of four, and a process this young has few. }
  for Handle := 1 to 4096 do
    if (Result = 0) and (GetFileType(Handle * 4) = FILE_TYPE_DISK) then
      if PathOf(Handle * 4) = Name then
        Result := Handle * 4;
end;

{ The second run is one of this process's own program, in the place of this process: the first part of the uninstaller,
  which whoever uninstalls waits for, is told by it when to end. Where it cannot be started, this one goes on, in the
  language FinalTools was installed in. }
function InitializeUninstall: Boolean;
var
  List: THandle;
begin
  Result := UninstallSilent or (Language = ActiveLanguage);
  if Result then
    Exit;
  Result := SayInOther('ConfirmUninstall', MB_YESNO or MB_ICONQUESTION or MB_DEFBUTTON2) = IDYES;
  if not Result then
    Exit;
  List := InstalledList;
  if List = 0 then
    Log('the open list of installed files is not found')
  else
    GoOnAs(ParamStr(0), '/secondphase=/firstphasewnd=/asked=', '/SECONDPHASE=' + AddQuotes(ExpandConstant('{uninstallexe}'))
      + ' /FIRSTPHASEWND=' + ExpandConstant('{param:FIRSTPHASEWND|0}') + ' /SILENT /ASKED=1', List);
end;

procedure InitializeUninstallProgressForm;
begin
  if not AskedInOther then
    Exit;
  UninstallProgressForm.Caption := Said('UninstallTitle');
  UninstallProgressForm.PageNameLabel.Caption := Said('UninstallTitle');
  UninstallProgressForm.PageDescriptionLabel.Caption := '';
  UninstallProgressForm.StatusLabel.Caption := Said('Uninstalling');
  UninstallProgressForm.CancelButton.Caption := Said('UninstallCancel');
end;

{ Whether a file or the shortcut Setup put in place is still there. }
function FilesLeft: Boolean;
var
  App: String;
begin
  App := ExpandConstant('{app}\');
  Result := FileExists(App + 'finaltools.exe') or FileExists(App + 'ft-screenshot.exe') or FileExists(App + 'ft-files.exe') or FileExists(App + 'LICENSE-APACHE') or FileExists(App + 'NOTICE')
#ifndef TEST
    or FileExists(ExpandConstant('{userprograms}\FinalTools.lnk'))
#endif
    ;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  case CurUninstallStep of
    usUninstall:
      begin
        HearPluginsOrStop;
        CloseLaunchersOrStop;
      end;
    usPostUninstall:
      begin
        RemoveOwnStartupEntry;
        if WantsDataDeleted then
          DeleteOwnedData;
      end;
    usDone:
      if AskedInOther then
        if FilesLeft then
          SayInOther('UninstalledMost', MB_OK or MB_ICONINFORMATION)
        else
          SayInOther('Uninstalled', MB_OK or MB_ICONINFORMATION);
  end;
end;
