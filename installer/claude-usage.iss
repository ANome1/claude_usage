#define AppName "Claude Usage"
#define AppExe "claude-usage.exe"
; Dossier de compilation : celui de CARGO_TARGET_DIR s'il est défini (projet sous OneDrive),
; sinon target\ à la racine du dépôt.
#ifndef TargetDir
  #define TargetDir GetEnv("CARGO_TARGET_DIR")
  #if TargetDir == ""
    #define TargetDir SourcePath + "..\target"
  #endif
#endif
#define AppVersion GetStringFileInfo(TargetDir + "\release\" + AppExe, "ProductVersion")
#if AppVersion == ""
  #error Compile d'abord le widget : cargo build --release
#endif
#define RunValue "claude-usage"

[Setup]
AppId={{F1848318-EB9E-49D9-99B2-AE197B03EA03}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=Claude-Usage-Setup-{#AppVersion}
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
VersionInfoDescription=Installation de {#AppName}
VersionInfoVersion={#AppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
Name: "autostart"; Description: "Démarrer avec Windows"

[Files]
Source: "{#TargetDir}\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{group}\Désinstaller {#AppName}"; Filename: "{uninstallexe}"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#RunValue}"; ValueData: """{app}\{#AppExe}"""; Tasks: autostart

[Run]
Filename: "{app}\{#AppExe}"; Description: "Lancer {#AppName}"; Flags: nowait postinstall skipifsilent

[Code]
procedure StopWidget();
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#AppExe}', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ResultCode: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    StopWidget();
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', '{#RunValue}');
  end;
  if (CurUninstallStep = usPostUninstall) and not UninstallSilent() then
  begin
    if MsgBox('Supprimer aussi tes réglages (position, taille) et le journal d''erreurs ?',
              mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    begin
      DelTree(ExpandConstant('{userappdata}\claude-usage'), True, True, True);
      DelTree(ExpandConstant('{localappdata}\claude-usage'), True, True, True);
    end;
  end;
end;
