[Setup]
AppId=E31n.Aurestia
AppName=Aurestia
AppVersion={#AppVersion}
AppPublisher=E31n
AppPublisherURL=https://github.com/E31n/Aurestia
AppSupportURL=https://github.com/E31n/Aurestia/issues
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
DefaultDirName={localappdata}\Programs\Aurestia
UninstallDisplayIcon={app}\aurestia-desktop.exe
OutputDir={#OutputDir}
OutputBaseFilename=aurestia-{#AppVersion}-windows-x86_64-setup
SolidCompression=yes

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#InputDir}\aurestia-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#InputDir}\aurestia.updates"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#InputDir}\aurestia.svg"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#InputDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#InputDir}\NOTICE.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#InputDir}\notices\*"; DestDir: "{app}\notices"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{userprograms}\Aurestia"; Filename: "{app}\aurestia-desktop.exe"
Name: "{userdesktop}\Aurestia"; Filename: "{app}\aurestia-desktop.exe"; Tasks: desktopicon
