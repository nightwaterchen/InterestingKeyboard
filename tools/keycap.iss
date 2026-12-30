#define ProductName "键帽模拟器"
#define ProductVersion "1.0"
#ifndef Payload
  #error Pass the prepared installation directory with /DPayload
#endif

[Setup]
AppId={{4ECCE759-3FD9-469A-93E2-755C64814219}
AppName={#ProductName}
AppVersion={#ProductVersion}
AppVerName={#ProductName} {#ProductVersion}
AppPublisher={#ProductName}
VersionInfoVersion=1.0.0.0
VersionInfoProductName={#ProductName}
VersionInfoDescription={#ProductName} {#ProductVersion} 安装程序
DefaultDirName={localappdata}\Programs\KeycapSimulator
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
DisableProgramGroupPage=yes
DisableDirPage=no
UninstallDisplayIcon={app}\keycap-overlay.exe
SetupIconFile=..\native\overlay\keycap.ico
OutputBaseFilename=KeycapSimulator-1.0-windows-x64-setup
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
UsePreviousTasks=yes

[Languages]
Name: "zhcn"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; Flags: unchecked

[Files]
Source: "{#Payload}\keycap-overlay.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Payload}\使用说明.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Payload}\键帽素材说明.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Payload}\第三方许可.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#Payload}\assets\*"; DestDir: "{app}\assets"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{userprograms}\{#ProductName}"; Filename: "{app}\keycap-overlay.exe"; WorkingDir: "{app}"
Name: "{userdesktop}\{#ProductName}"; Filename: "{app}\keycap-overlay.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\keycap-overlay.exe"; Description: "启动{#ProductName}"; Flags: nowait postinstall skipifsilent

[Code]
// 只清理由本安装位置创建的当前账户登录任务，保留设置与用户导入文件。
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Service, Folder, Task, Actions, Action: Variant;
  TaskName: String;
begin
  if CurUninstallStep <> usUninstall then Exit;
  try
    Service := CreateOleObject('Schedule.Service');
    Service.Connect;
    Folder := Service.GetFolder('\');
    TaskName := '键帽模拟器 - 登录启动 (' + String(Service.ConnectedUser) + '@' +
      String(Service.ConnectedDomain) + ')';
    Task := Folder.GetTask(TaskName);
    Actions := Task.Definition.Actions;
    if Actions.Count <> 1 then Exit;
    Action := Actions.Item(1);
    if CompareText(String(Action.Path), ExpandConstant('{app}\keycap-overlay.exe')) = 0 then
      Folder.DeleteTask(TaskName, 0);
  except
    Log('没有对应登录任务或任务不可用。' + GetExceptionMessage);
  end;
end;
