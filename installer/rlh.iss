; Radeon 本地助手（Radeon Local Helper）安装包（Inno Setup 6）。按当前用户安装，不需要管理员权限。
; 构建：ISCC.exe /DAppVersion=0.1.0 installer\rlh.iss（先 cargo build --release）
;
; 安装：程序装到 %LOCALAPPDATA%\Programs\RadeonLocalHelper，加入用户 PATH，建开始菜单入口。
;       11-27 改名前装在别的目录（默认 %LOCALAPPDATA%\Programs\AMDLocalLLMHelper，程序叫 alh.exe）的，
;       升级时停掉旧本地服务接口，把旧目录移出 PATH 并删掉旧程序文件。数据目录由程序首次启动时自行改名迁移。
; 卸载：先停掉本程序启动的本地服务（lemond、llama-server、rlh serve），再删程序、PATH 和入口；
;       询问是否删除已下载的模型和数据（%LOCALAPPDATA%\RadeonLocalHelper，还没迁移的旧目录 AMDLocalLLMHelper 一并处理，默认保留）。
;       静默卸载默认保留，加 /DELETEDATA 则删除。
;       Radeon Arena 登录凭据（%USERPROFILE%\.config\amd-local-deploy）与 radeon-mcp 共用，不删。

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
; 图标文件名带内容哈希：换图标后快捷方式指向新文件名，Windows 图标缓存不会继续显示旧图标
#define IconTag Copy(GetSHA1OfFile(AddBackslash(SourcePath) + "..\assets\rlh.ico"), 1, 8)

#define AppName "Radeon Local Helper"
#define AppExe "rlh.exe"

[Setup]
AppId={{6C3E7A52-4B1D-4F2E-9C3A-5E1B2C7D9A10}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Radeon Arena
AppPublisherURL=https://radeon-arena.com
DefaultDirName={localappdata}\Programs\RadeonLocalHelper
; 不沿用上次的安装目录（改名前默认装在 ...\Programs\AMDLocalLLMHelper）
UsePreviousAppDir=no
DefaultGroupName=Radeon Local Helper
; 不沿用上次的开始菜单文件夹名（否则 11-27 改名前装过的会一直留在“AMD Local LLM Helper”下）
UsePreviousGroup=no
DisableProgramGroupPage=yes
DisableDirPage=no
; 每次都让用户选安装位置（选完直接点“安装”）；不问附加任务：桌面快捷方式和 PATH 总是加上；不显示“准备安装”确认页
DisableReadyPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\target\installer
OutputBaseFilename=RadeonLocalHelper-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=yes
ChangesAssociations=yes
CloseApplications=yes
RestartApplications=no
UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\rlh-{#IconTag}.ico
SetupIconFile=..\assets\rlh.ico
VersionInfoVersion={#AppVersion}

[Languages]
Name: "zh"; MessagesFile: "ChineseSimplified.isl"

[Files]
Source: "..\assets\rlh.ico"; DestDir: "{app}"; DestName: "rlh-{#IconTag}.ico"; Flags: ignoreversion
Source: "..\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\rlh-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\docs\开发说明.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "..\docs\本地服务接口.md"; DestDir: "{app}\docs"; Flags: ignoreversion

[InstallDelete]
; 删掉旧版本的图标文件（改名前叫 alh-*.ico，旧程序 alh.exe / alh-gui.exe 也删）
Type: files; Name: "{app}\rlh-*.ico"
Type: files; Name: "{app}\alh-*.ico"
Type: files; Name: "{app}\alh.exe"
Type: files; Name: "{app}\alh-gui.exe"
; 11-27 改名（AMD Local LLM Helper → Radeon Local Helper）：删掉旧名字的开始菜单和桌面快捷方式
Type: filesandordirs; Name: "{userprograms}\AMD Local LLM Helper"
Type: files; Name: "{userdesktop}\AMD Local LLM Helper.lnk"

[Icons]
Name: "{group}\Radeon Local Helper"; Filename: "{app}\rlh-gui.exe"; WorkingDir: "{app}"; IconFilename: "{app}\rlh-{#IconTag}.ico"
Name: "{userdesktop}\Radeon Local Helper"; Filename: "{app}\rlh-gui.exe"; WorkingDir: "{app}"; IconFilename: "{app}\rlh-{#IconTag}.ico"
Name: "{group}\登录 Radeon Arena（GitHub）"; Filename: "{cmd}"; Parameters: "/k ""{app}\{#AppExe}"" login"; WorkingDir: "{app}"
Name: "{group}\Radeon Local Helper 命令行"; Filename: "{cmd}"; Parameters: "/k ""set PATH={app};%PATH% && rlh --help"""; WorkingDir: "{%USERPROFILE}"
Name: "{group}\启动本地服务接口"; Filename: "{app}\{#AppExe}"; Parameters: "serve"; WorkingDir: "{app}"
Name: "{group}\卸载 Radeon Local Helper"; Filename: "{uninstallexe}"

[Run]
; 刷新 Windows 图标缓存：升级换了图标时，桌面和开始菜单不会继续显示旧图标
Filename: "{sys}\ie4uinit.exe"; Parameters: "-show"; Flags: runhidden skipifdoesntexist
Filename: "{app}\rlh-gui.exe"; Description: "打开 Radeon Local Helper"; Flags: postinstall nowait skipifsilent; Check: GuiNotReopened

[UninstallRun]
; 停止本程序启动的 lemond / llama-server 和本地服务接口（rlh serve）
Filename: "{app}\{#AppExe}"; Parameters: "stop"; Flags: runhidden waituntilterminated; RunOnceId: "StopServices"

[UninstallDelete]
; 图形界面的登录确认和窗口配置：卸载后再装要重新登录
Type: files; Name: "{localappdata}\RadeonLocalHelper\app-session"
Type: filesandordirs; Name: "{localappdata}\RadeonLocalHelper\webview"
Type: files; Name: "{localappdata}\AMDLocalLLMHelper\app-session"
Type: filesandordirs; Name: "{localappdata}\AMDLocalLLMHelper\webview"

[Code]
const
  EnvKey = 'Environment';

function PathContains(const Paths, Dir: string): Boolean;
begin
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Paths) + ';') > 0;
end;

procedure AddToPath(const Dir: string);
var
  Paths: string;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Paths) then
    Paths := '';
  if PathContains(Paths, Dir) then
    exit;
  if (Paths <> '') and (Copy(Paths, Length(Paths), 1) <> ';') then
    Paths := Paths + ';';
  RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Paths + Dir);
end;

procedure RemoveFromPath(const Dir: string);
var
  Paths: string;
  P: Integer;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Paths) then
    exit;
  Paths := ';' + Paths + ';';
  P := Pos(';' + Uppercase(Dir) + ';', Uppercase(Paths));
  if P = 0 then
    exit;
  Delete(Paths, P, Length(Dir) + 1);
  if Copy(Paths, 1, 1) = ';' then
    Delete(Paths, 1, 1);
  if Copy(Paths, Length(Paths), 1) = ';' then
    Delete(Paths, Length(Paths), 1);
  RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Paths);
end;

var
  GuiWasOpen: Boolean;
  { 上次安装的目录（改名前可能是 ...\Programs\AMDLocalLLMHelper）；与这次不同时装完清掉 }
  OldAppDir: String;

{ 升级会停掉本地服务，已打开的界面窗口就连不上了（点登录会报 Failed to fetch）。
  所以升级前关掉本程序的界面窗口（只关用助手专用浏览器配置 webview 的 Edge 进程），装完再重新打开。 }
function CloseGuiWindows(): Boolean;
var
  Code: Integer;
begin
  Result := False;
  if Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
      '-NoProfile -NonInteractive -Command "$p = Get-CimInstance Win32_Process | Where-Object { $_.Name -eq ''msedge.exe'' -and ($_.CommandLine -like ''*RadeonLocalHelper\webview*'' -or $_.CommandLine -like ''*AMDLocalLLMHelper\webview*'') }; if ($p) { $p | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }; exit 10 }; exit 0"',
      '', SW_HIDE, ewWaitUntilTerminated, Code) then
    Result := Code = 10;
end;

function GuiNotReopened(): Boolean;
begin
  Result := not GuiWasOpen;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  GuiWasOpen := CloseGuiWindows();
  if not RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{6C3E7A52-4B1D-4F2E-9C3A-5E1B2C7D9A10}_is1',
      'Inno Setup: App Path', OldAppDir) then
    OldAppDir := '';
  { 升级前只停掉旧版的本地服务接口（释放 exe），已部署的模型服务继续运行。改名前的程序叫 alh.exe }
  if FileExists(ExpandConstant('{app}\{#AppExe}')) then
    Exec(ExpandConstant('{app}\{#AppExe}'), 'shutdown', '', SW_HIDE, ewWaitUntilTerminated, Code);
  if (OldAppDir <> '') and FileExists(AddBackslash(OldAppDir) + 'alh.exe') then
    Exec(AddBackslash(OldAppDir) + 'alh.exe', 'shutdown', '', SW_HIDE, ewWaitUntilTerminated, Code);
  if (OldAppDir <> '') and FileExists(AddBackslash(OldAppDir) + 'rlh.exe') then
    Exec(AddBackslash(OldAppDir) + 'rlh.exe', 'shutdown', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
begin
  if CurStep = ssPostInstall then
  begin
    AddToPath(ExpandConstant('{app}'));
    { 旧安装目录和这次不同（改名前的 ...\Programs\AMDLocalLLMHelper）：移出 PATH，删掉旧程序文件和目录 }
    if (OldAppDir <> '') and (CompareText(RemoveBackslashUnlessRoot(OldAppDir), RemoveBackslashUnlessRoot(ExpandConstant('{app}'))) <> 0) then
    begin
      RemoveFromPath(RemoveBackslashUnlessRoot(OldAppDir));
      { 只删本程序自己的文件，目录空了才删目录（万一用户装在放了别的东西的目录里） }
      DelTree(AddBackslash(OldAppDir) + 'alh*.exe', False, True, False);
      DelTree(AddBackslash(OldAppDir) + 'alh-*.ico', False, True, False);
      DelTree(AddBackslash(OldAppDir) + 'rlh*.exe', False, True, False);
      DelTree(AddBackslash(OldAppDir) + 'rlh-*.ico', False, True, False);
      DelTree(AddBackslash(OldAppDir) + 'unins000.*', False, True, False);
      DeleteFile(AddBackslash(OldAppDir) + 'docs\开发说明.md');
      DeleteFile(AddBackslash(OldAppDir) + 'docs\本地服务接口.md');
      RemoveDir(AddBackslash(OldAppDir) + 'docs');
      RemoveDir(OldAppDir);
    end;
    { 升级前界面开着的，装完自动重新打开（会重新拉起本地服务） }
    if GuiWasOpen then
      Exec(ExpandConstant('{app}\rlh-gui.exe'), '', ExpandConstant('{app}'), SW_SHOWNORMAL, ewNoWait, Code);
  end;
end;

function HasParam(const Name: string): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), Name) = 0 then
      Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: string;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    RemoveFromPath(ExpandConstant('{app}'));
    { 数据目录：改名后是 RadeonLocalHelper；还没迁移的老用户仍是 AMDLocalLLMHelper }
    DataDir := ExpandConstant('{localappdata}\RadeonLocalHelper');
    if not DirExists(DataDir) then
      DataDir := ExpandConstant('{localappdata}\AMDLocalLLMHelper');
    if DirExists(DataDir) then
    begin
      if HasParam('/DELETEDATA') or
         (SuppressibleMsgBox('是否同时删除已下载的模型、引擎和数据？' + #13#10 + DataDir + #13#10#13#10 +
            '选“否”则保留，重新安装后可直接使用。', mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES) then
        DelTree(DataDir, True, True, True);
    end;
  end;
end;
