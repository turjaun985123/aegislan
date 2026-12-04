; AegisLAN — Inno Setup installer script (v2.5.0).
; Built in CI on the Windows runner (Inno Setup 6 ships with the
; GitHub windows images). The one aegislan.exe is both the headless
; CLI server and the GUI: shortcuts pass --gui, and the binary
; detaches from its console in GUI mode, so the double-click
; experience is a window, never a stray console.
; The installer is UNSIGNED (the project has no code-signing
; certificate) — Windows SmartScreen may warn on first run.

[Setup]
AppId={{6D2F1B8E-3C4A-4E7D-9A5B-1F2C3D4E5F60}
AppName=AegisLAN
AppVersion=2.5.0
AppVerName=AegisLAN 2.5.0
AppPublisher=turjaun985123
AppPublisherURL=https://github.com/turjaun985123/aegislan
AppSupportURL=https://github.com/turjaun985123/aegislan
DefaultDirName={autopf}\AegisLAN
DefaultGroupName=AegisLAN
DisableProgramGroupPage=yes
OutputDir=..\..\dist
OutputBaseFilename=aegislan-windows-x86_64-setup
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayName=AegisLAN 2.5.0
UninstallDisplayIcon={app}\aegislan.exe
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"

[Files]
Source: "..\..\server-rs\target\release\aegislan.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\AegisLAN"; Filename: "{app}\aegislan.exe"; Parameters: "--gui"; Comment: "Open the AegisLAN desktop app"
Name: "{group}\AegisLAN server (console)"; Filename: "{app}\aegislan.exe"; Comment: "Run the headless server in this folder's terminal"
Name: "{group}\Uninstall AegisLAN"; Filename: "{uninstallexe}"
Name: "{autodesktop}\AegisLAN"; Filename: "{app}\aegislan.exe"; Parameters: "--gui"; Tasks: desktopicon; Comment: "Open the AegisLAN desktop app"

[Run]
Filename: "{app}\aegislan.exe"; Parameters: "--gui"; Description: "Launch AegisLAN"; Flags: nowait postinstall skipifsilent
