[Setup]
AppId=DiskOtterDesktop
AppName=DiskOtter
AppVersion={#AppVersion}
VersionInfoVersion={#AppVersion}.0
AppPublisher=DiskOtter
DefaultDirName={localappdata}\Programs\DiskOtter
DefaultGroupName=DiskOtter
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#Destination}
OutputBaseFilename=DiskOtter-Setup-x64
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\DiskOtter.exe
CloseApplications=yes
RestartApplications=no
[Files]
Source: "{#Binary}"; DestDir: "{app}"; DestName: "DiskOtter.exe"; Flags: ignoreversion
[Icons]
Name: "{group}\DiskOtter"; Filename: "{app}\DiskOtter.exe"
Name: "{group}\Uninstall DiskOtter"; Filename: "{uninstallexe}"
[Run]
Filename: "{app}\DiskOtter.exe"; Description: "Launch DiskOtter"; Flags: postinstall nowait skipifsilent unchecked
