[Setup]
AppId=io.gizlet.overeaten
AppName=Overeaten
AppVersion={#Version}
DefaultDirName={localappdata}\Programs\Overeaten
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
Compression=lzma2
SolidCompression=yes
UninstallDisplayIcon={app}\bin\overeaten.exe

[Files]
Source: "{#Source}\bin\*"; DestDir: "{app}\bin"; Flags: ignoreversion
Source: "{#Source}\assets\*"; DestDir: "{app}\assets"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#Source}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\Overeaten"; Filename: "{app}\bin\overeaten.exe"; WorkingDir: "{app}"
