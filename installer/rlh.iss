; Radeon 部署助手（Radeon Deploy Helper）安装包（Inno Setup 6）。按当前用户安装，不需要管理员权限。
; 对外安装包只由 GitHub Actions（.github/workflows/release.yml）构建；本机构建只用于本机测试：
;       ISCC.exe /DAppVersion=0.3.0 installer\rlh.iss（先 cargo build --release）
; 安装时先选语言（简体中文 / English），使用条款（docs/terms-of-use.txt）由 split-terms.ps1 按语言拆分。
;
; 安装：程序装到 %LOCALAPPDATA%\Programs\RadeonLocalHelper，加入用户 PATH，建开始菜单入口。
;       升级时如果上次装在别的目录，停掉旧本地服务接口，把旧目录移出 PATH 并删掉旧程序文件。
; 卸载：先停掉本程序启动的本地服务（lemond、llama-server、rlh serve），再删程序、PATH 和入口；
;       询问是否删除已下载的模型和数据（%LOCALAPPDATA%\RadeonLocalHelper，默认保留）。
;       再询问是否删除 Radeon Arena 登录凭据（%USERPROFILE%\.config\radeon-arena，与 radeon-mcp 共用，删除后两边都要重新登录，默认保留）。
;       静默卸载默认都保留，加 /DELETEDATA 则都删除。

#ifndef AppVersion
  #define AppVersion "0.3.0"
#endif
; 图标文件名带内容哈希：换图标后快捷方式指向新文件名，Windows 图标缓存不会继续显示旧图标
#define IconTag Copy(GetSHA1OfFile(AddBackslash(SourcePath) + "..\assets\rlh.ico"), 1, 8)

; 使用条款按语言拆成两份（安装时按所选语言显示）
#if Exec("powershell.exe", "-NoProfile -ExecutionPolicy Bypass -File split-terms.ps1", SourcePath, 1) != 0
  #error 拆分使用条款失败（installer\split-terms.ps1）
#endif

#define AppName "Radeon Deploy Helper"
#define AppExe "rlh.exe"

[Setup]
AppId={{6C3E7A52-4B1D-4F2E-9C3A-5E1B2C7D9A10}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Radeon Arena
AppPublisherURL=https://radeon-arena.com
DefaultDirName={localappdata}\Programs\RadeonLocalHelper
; 每次都按默认目录安装，不沿用上次的选择
UsePreviousAppDir=no
DefaultGroupName=Radeon Deploy Helper
UsePreviousGroup=no
DisableProgramGroupPage=yes
DisableDirPage=no
; 每次都让用户选安装位置（选完直接点“安装”）；不问附加任务：桌面快捷方式和 PATH 总是加上；不显示“准备安装”确认页
DisableReadyPage=yes
PrivilegesRequired=lowest
; 先选安装语言（简体中文 / English），之后的页面和使用条款都按所选语言显示
ShowLanguageDialog=yes
; 安装前显示使用条款（按语言，见 [Languages]），同意才能继续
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
Name: "zh"; MessagesFile: "ChineseSimplified.isl"; LicenseFile: "..\target\installer-terms\terms-zh.txt"
Name: "en"; MessagesFile: "compiler:Default.isl"; LicenseFile: "..\target\installer-terms\terms-en.txt"

[CustomMessages]
zh.SignIn=登录 Radeon Arena（GitHub）
en.SignIn=Sign in to Radeon Arena (GitHub)
zh.CommandLine=Radeon Deploy Helper 命令行
en.CommandLine=Radeon Deploy Helper command line
zh.StartService=启动本地服务接口
en.StartService=Start the local service
zh.Uninstall=卸载 Radeon Deploy Helper
en.Uninstall=Uninstall Radeon Deploy Helper
zh.OpenApp=打开 Radeon Deploy Helper
en.OpenApp=Open Radeon Deploy Helper
zh.AskDeleteData=是否同时删除已下载的模型、引擎和数据？
en.AskDeleteData=Also delete the downloaded models, engines and data?
zh.KeepData=选“否”则保留，重新安装后可直接使用。
en.KeepData=Choose No to keep them for use after reinstalling.
zh.AskDeleteAccount=是否同时删除账户信息和个人设置？
en.AskDeleteAccount=Also delete your account information and settings?
zh.KeepAccount=选“否”则保留，重新安装后无需再次登录。
en.KeepAccount=Choose No to keep them; you will not need to sign in again after reinstalling.

[Files]
Source: "..\assets\rlh.ico"; DestDir: "{app}"; DestName: "rlh-{#IconTag}.ico"; Flags: ignoreversion
Source: "..\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\rlh-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\docs\development.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "..\docs\local-service-api.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "..\docs\terms-of-use.txt"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[InstallDelete]
; 删掉旧版本的图标文件（文件名带内容哈希）
Type: files; Name: "{app}\rlh-*.ico"
; 改名前（Radeon Local Helper）的开始菜单文件夹和桌面快捷方式
Type: filesandordirs; Name: "{userprograms}\Radeon Local Helper"
Type: files; Name: "{userdesktop}\Radeon Local Helper.lnk"
; 0.3.0 及更早版本的中文文件名文档（之后改为英文文件名）
Type: files; Name: "{app}\docs\开发说明.md"
Type: files; Name: "{app}\docs\本地服务接口.md"
Type: files; Name: "{app}\docs\使用条款.txt"

[Icons]
Name: "{group}\Radeon Deploy Helper"; Filename: "{app}\rlh-gui.exe"; WorkingDir: "{app}"; IconFilename: "{app}\rlh-{#IconTag}.ico"
Name: "{userdesktop}\Radeon Deploy Helper"; Filename: "{app}\rlh-gui.exe"; WorkingDir: "{app}"; IconFilename: "{app}\rlh-{#IconTag}.ico"
Name: "{group}\{cm:SignIn}"; Filename: "{cmd}"; Parameters: "/k ""{app}\{#AppExe}"" login"; WorkingDir: "{app}"
Name: "{group}\{cm:CommandLine}"; Filename: "{cmd}"; Parameters: "/k ""set PATH={app};%PATH% && rlh --help"""; WorkingDir: "{%USERPROFILE}"
Name: "{group}\{cm:StartService}"; Filename: "{app}\{#AppExe}"; Parameters: "serve"; WorkingDir: "{app}"
Name: "{group}\{cm:Uninstall}"; Filename: "{uninstallexe}"

[Run]
; 刷新 Windows 图标缓存：升级换了图标时，桌面和开始菜单不会继续显示旧图标
Filename: "{sys}\ie4uinit.exe"; Parameters: "-show"; Flags: runhidden skipifdoesntexist
Filename: "{app}\rlh-gui.exe"; Description: "{cm:OpenApp}"; Flags: postinstall nowait skipifsilent; Check: GuiNotReopened

[UninstallRun]
; 停止本程序启动的 lemond / llama-server 和本地服务接口（rlh serve）
Filename: "{app}\{#AppExe}"; Parameters: "stop"; Flags: runhidden waituntilterminated; RunOnceId: "StopServices"

[UninstallDelete]
; 图形界面的登录确认和窗口配置：卸载后再装要重新登录
Type: files; Name: "{localappdata}\RadeonLocalHelper\app-session"
Type: filesandordirs; Name: "{localappdata}\RadeonLocalHelper\webview"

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
  { 上次安装的目录；与这次不同时装完清掉 }
  OldAppDir: String;

{ 升级会停掉本地服务，已打开的界面窗口就连不上了（点登录会报 Failed to fetch）。
  所以升级前关掉本程序的界面窗口（只关用助手专用浏览器配置 webview 的 Edge 进程），装完再重新打开。 }
function CloseGuiWindows(): Boolean;
var
  Code: Integer;
begin
  Result := False;
  if Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
      '-NoProfile -NonInteractive -Command "$p = Get-CimInstance Win32_Process | Where-Object { $_.Name -eq ''msedge.exe'' -and ($_.CommandLine -like ''*RadeonLocalHelper\webview*'') }; if ($p) { $p | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }; exit 10 }; exit 0"',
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
  { 升级前只停掉旧版的本地服务接口（释放 exe），已部署的模型服务继续运行 }
  if FileExists(ExpandConstant('{app}\{#AppExe}')) then
    Exec(ExpandConstant('{app}\{#AppExe}'), 'shutdown', '', SW_HIDE, ewWaitUntilTerminated, Code);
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
    { 旧安装目录和这次不同：移出 PATH，删掉旧程序文件和目录 }
    if (OldAppDir <> '') and (CompareText(RemoveBackslashUnlessRoot(OldAppDir), RemoveBackslashUnlessRoot(ExpandConstant('{app}'))) <> 0) then
    begin
      RemoveFromPath(RemoveBackslashUnlessRoot(OldAppDir));
      { 只删本程序自己的文件，目录空了才删目录（万一用户装在放了别的东西的目录里） }
      DelTree(AddBackslash(OldAppDir) + 'rlh*.exe', False, True, False);
      DelTree(AddBackslash(OldAppDir) + 'rlh-*.ico', False, True, False);
      DelTree(AddBackslash(OldAppDir) + 'unins000.*', False, True, False);
      DeleteFile(AddBackslash(OldAppDir) + 'docs\开发说明.md');
      DeleteFile(AddBackslash(OldAppDir) + 'docs\本地服务接口.md');
      DeleteFile(AddBackslash(OldAppDir) + 'docs\使用条款.txt');
      DeleteFile(AddBackslash(OldAppDir) + 'docs\development.md');
      DeleteFile(AddBackslash(OldAppDir) + 'docs\local-service-api.md');
      DeleteFile(AddBackslash(OldAppDir) + 'docs\terms-of-use.txt');
      DeleteFile(AddBackslash(OldAppDir) + 'LICENSE.txt');
      RemoveDir(AddBackslash(OldAppDir) + 'docs');
      RemoveDir(OldAppDir);
    end;
    { 第一次安装：界面语言跟安装时选的语言（已有设置不改） }
    if not FileExists(ExpandConstant('{localappdata}\RadeonLocalHelper\settings.json')) then
    begin
      ForceDirectories(ExpandConstant('{localappdata}\RadeonLocalHelper'));
      SaveStringToFile(ExpandConstant('{localappdata}\RadeonLocalHelper\settings.json'),
        '{"language": "' + ActiveLanguage + '"}', False);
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

// 账户信息、个人设置等用户数据所在目录；以后新增此类目录只需加在这里
function UserDataDirs: TArrayOfString;
begin
  SetArrayLength(Result, 1);
  Result[0] := ExpandConstant('{%USERPROFILE}\.config\radeon-arena');
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: string;
  Dirs: TArrayOfString;
  I: Integer;
  Found: Boolean;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    RemoveFromPath(ExpandConstant('{app}'));
    DataDir := ExpandConstant('{localappdata}\RadeonLocalHelper');
    if DirExists(DataDir) then
    begin
      if HasParam('/DELETEDATA') or
         (SuppressibleMsgBox(CustomMessage('AskDeleteData') + #13#10 + DataDir + #13#10#13#10 +
            CustomMessage('KeepData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES) then
        DelTree(DataDir, True, True, True);
    end;
    Dirs := UserDataDirs;
    Found := False;
    for I := 0 to GetArrayLength(Dirs) - 1 do
      if DirExists(Dirs[I]) then
        Found := True;
    if Found and (HasParam('/DELETEDATA') or
       (SuppressibleMsgBox(CustomMessage('AskDeleteAccount') + #13#10#13#10 +
          CustomMessage('KeepAccount'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES)) then
      for I := 0 to GetArrayLength(Dirs) - 1 do
        if DirExists(Dirs[I]) then
          DelTree(Dirs[I], True, True, True);
  end;
end;
