; O instalador do Windows: Nekoyobu_Setup.exe. Feito com o Inno Setup 6.
; Uso: ISCC /DVersion=0.22.0 /DSource=<pasta com Nekoyobu.exe e as licenças> instalador\nekoyobu.iss
;
; Só para mim: na pasta da pessoa, sem pedir administrador. Para todos: em Arquivos de Programas.
; A conta e as conversas ficam onde o programa portátil as deixa, e desinstalar não as apaga.

#ifndef Version
  #error Falta /DVersion
#endif
#ifndef Source
  #error Falta /DSource
#endif
#define Name "Nekoyobu"
#define Program "Nekoyobu.exe"

[Setup]
; Nunca muda: é por ele que o Windows sabe que é o mesmo programa. O programa também o lê, em
; crates/window/src/shared.rs.
AppId={{7E3C5B0A-52B1-4C8F-9B57-9D0B7C6E4A21}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name} {#Version}
AppPublisher={#Name}
AppPublisherURL=https://nekoyobu.gmaier.com.br/
AppSupportURL=https://nekoyobu.gmaier.com.br/
VersionInfoVersion={#Version}
DefaultDirName={autopf}\{#Name}
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename=Nekoyobu_Setup
SetupIconFile=..\assets\brand\Nekoyobu.ico
UninstallDisplayIcon={app}\{#Program}
UninstallDisplayName={#Name}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; Aberto, ele pode estar em uma chamada: quem fecha é a pessoa.
AppMutex=Nekoyobu-unico,BandoLargo-unico
CloseApplications=no
ShowLanguageDialog=auto

[Languages]
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[CustomMessages]
ptbr.NoMedia=Este Windows não tem os Recursos de Mídia, e o Nekoyobu não abre sem eles.%n%nEm Configurações, Sistema, Recursos opcionais, adicione “Pacote de Recursos de Mídia” e reinicie o computador.%n%nInstalar mesmo assim?
en.NoMedia=This Windows has no Media Features, and Nekoyobu cannot open without them.%n%nIn Settings, System, Optional features, add “Media Feature Pack” and restart the computer.%n%nInstall anyway?
es.NoMedia=Este Windows no tiene las Características multimedia, y Nekoyobu no se abre sin ellas.%n%nEn Configuración, Sistema, Características opcionales, añade “Media Feature Pack” y reinicia el equipo.%n%n¿Instalar de todos modos?

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Source}\{#Program}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\{#Program}"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\{#Program}"; Tasks: desktopicon

[Run]
; Para todos, a pessoa já deu a permissão: o Windows não precisa perguntar de novo na primeira voz.
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""{#Name}"" program=""{app}\{#Program}"""; Flags: runhidden; Check: IsAdminInstallMode
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""{#Name}"" dir=in action=allow program=""{app}\{#Program}"" enable=yes profile=any"; Flags: runhidden; Check: IsAdminInstallMode
Filename: "{app}\{#Program}"; Description: "{cm:LaunchProgram,{#Name}}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[UninstallRun]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""{#Name}"" program=""{app}\{#Program}"""; Flags: runhidden; RunOnceId: "firewall"; Check: IsAdminInstallMode

[UninstallDelete]
; O que o programa baixa para se atualizar.
Type: filesandordirs; Name: "{app}\Nekoyobu-atualizacao"
Type: dirifempty; Name: "{app}"

[Code]
function InitializeSetup: Boolean;
begin
  Result := True;
  { Só falta nas edições N do Windows. }
  if not FileExists(ExpandConstant('{sys}\mfplat.dll')) then
    Result := SuppressibleMsgBox(CustomMessage('NoMedia'), mbConfirmation, MB_YESNO, IDYES) = IDYES;
end;

{ Abrir com o computador, se for este programa que abre. }
procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Line: String;
begin
  if Step <> usPostUninstall then
    Exit;
  if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', '{#Name}', Line)
    and (Pos(Lowercase(ExpandConstant('{app}\')), Lowercase(Line)) > 0) then
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', '{#Name}');
end;
