{ Silent upgrades only. Do not infer installation ownership from a filename. }
const
  AppRegistration = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{4C168509-3289-45F9-B65B-3B8DD868CCD5}_is1';
var
  RegisteredDir: String;
  SavedFiles, SavedHashes, NewFiles, NewHashes: TArrayOfString;
  UpdatingFiles, UpdateCommitted: Boolean;

function ReadInstalled(Key: String; var Value: String): Boolean;
begin
  Result := RegQueryStringValue(HKCU64, AppRegistration, Key, Value);
end;

function HasSwitch(const Switch: String): Boolean;
var
  I: Integer;
begin
  Result := True;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), Switch) = 0 then Exit;
  Result := False;
end;

function PlainFolders(Path: String): Boolean;
var
  Parent: String;
begin
  Result := False;
  while Length(Path) > 3 do begin
    if (DirExists(Path) or FileExists(Path)) and not IsPlain(Path, True) then Exit;
    Parent := ExtractFileDir(Path);
    if Parent = Path then Exit;
    Path := Parent;
  end;
  Result := (Length(Path) = 3) and (Copy(Path, 2, 2) = ':\');
end;

function InitializeSetup: Boolean;
var
  Param, Dir, V, Choices, Tasks, UninstallCmd: String;
  Previous, Target: Int64;
begin
  Param := ExpandConstant('{param:OPVIDUPDATE|}');
  Result := Param = '';
  if Result then Exit;
  Log('OPvid: checking update registration');
  if (Param <> '1') or not HasSwitch('/VERYSILENT') or
     not HasSwitch('/SUPPRESSMSGBOXES') or not HasSwitch('/NORESTART') then Exit;
  Dir := RemoveBackslashUnlessRoot(ExpandConstant('{param:DIR|}'));
  if (Dir = '') or not ReadInstalled('Inno Setup: App Path', RegisteredDir) or
     (CompareText(Dir, RegisteredDir) <> 0) or not PlainFolders(Dir) or
     not ReadInstalled('UninstallString', UninstallCmd) or
     (CompareText(UninstallCmd, '"' + Dir + '\unins000.exe"') <> 0) or
     not IsPlain(Dir + '\opvid2.exe', False) or
     not IsPlain(Dir + '\unins000.exe', False) or
     not IsPlain(Dir + '\unins000.dat', False) or
     not ReadInstalled('DisplayVersion', V) or not StrToVersion(V, Previous) or
     not StrToVersion('{#Version}', Target) or (ComparePackedVersion(Previous, Target) > 0) or
     not ReadInstalled('Inno Setup: Selected Components', Choices) or
     not ReadInstalled('Inno Setup: Selected Tasks', Tasks) then Exit;
  Choices := ',' + Lowercase(Choices) + ',';
  if Pos(',main,', Choices) = 0 then Exit;
  KeepMCP := Pos(',mcp,', Choices) > 0;
  KeepGPU := Pos(',gpu,', Choices) > 0;
  KeepDesktop := Pos(',desktopicon,', ',' + Lowercase(Tasks) + ',') > 0;
  UpdateRequested := True;
  Result := True;
end;

function ApplyUpdateChoices: Boolean;
begin
  Result := False;
  if CompareText(ExpandConstant('{app}'), RegisteredDir) <> 0 then Exit;
  if KeepGPU then WizardSelectComponents('gpu') else WizardSelectComponents('!gpu');
  if KeepMCP then WizardSelectComponents('mcp') else WizardSelectComponents('!mcp');
  if KeepDesktop then WizardSelectTasks('desktopicon') else WizardSelectTasks('!desktopicon');
  Result := WizardIsComponentSelected('main') and
    (WizardIsComponentSelected('gpu') = KeepGPU) and
    (WizardIsComponentSelected('mcp') = KeepMCP) and
    (WizardIsTaskSelected('desktopicon') = KeepDesktop);
end;

procedure SaveOriginal(const Rel: String);
var
  Path, Saved, Hash: String;
  N: Integer;
begin
  Path := RegisteredDir + '\' + Rel;
  if not PlainFolders(ExtractFileDir(Path)) or DirExists(Path) then Abort;
  if not FileExists(Path) then Exit;
  if not IsPlain(Path, False) or Locked(Path) then begin
    Log('OPvid update: file in use or unsafe: ' + Rel);
    Abort;
  end;
  Saved := WorkDir + '\rollback\' + Rel;
  Hash := GetSHA256OfFile(Path);
  if not ForceDirectories(ExtractFileDir(Saved)) or not CopyFile(Path, Saved, True) or
     (GetSHA256OfFile(Saved) <> Hash) then Abort;
  N := GetArrayLength(SavedFiles);
  SetArrayLength(SavedFiles, N + 1);
  SetArrayLength(SavedHashes, N + 1);
  SavedFiles[N] := Rel;
  SavedHashes[N] := Hash;
end;

{ ssInstall runs before Inno touches any program files. Its normal rollback
  removes new files, but does not keep a copy of the overwritten bytes. }
procedure StartUpdate;
var
  I, N, Mark: Integer;
  Pack, Rel, Line, Hash: String;
begin
  if not Installed or not PlainFolders(RegisteredDir) or
     (CompareText(ExpandConstant('{app}'), RegisteredDir) <> 0) or
     Locked(RegisteredDir + '\opvid2.exe') or Locked(RegisteredDir + '\opvid2-mcp.exe') then Abort;
  for I := 0 to GetArrayLength(Inventory) - 1 do begin
    Line := Inventory[I];
    Mark := Pos('|', Line);
    Pack := Copy(Line, 1, Mark - 1);
    if (Pack <> 'main') and not ((Pack = 'gpu') and KeepGPU) and
       not ((Pack = 'mcp') and KeepMCP) and not Fetched(Pack) then Continue;
    Hash := Copy(Line, Mark + 1, 64);
    Rel := Copy(Line, Mark + 66, Length(Line));
    if (Rel = '') or (Pos('..', Rel) <> 0) or (Pos(':', Rel) <> 0) or
       (Pos('/', Rel) <> 0) or (Copy(Rel, 1, 1) = '\') then Abort;
    SaveOriginal(Rel);
    N := GetArrayLength(NewFiles);
    SetArrayLength(NewFiles, N + 1);
    SetArrayLength(NewHashes, N + 1);
    NewFiles[N] := Rel;
    NewHashes[N] := Hash;
  end;
  if GetArrayLength(NewFiles) = 0 then Abort;
  SaveOriginal('THIRD-PARTY-LICENSES.txt');
  SaveOriginal('THIRD-PARTY.txt');
  SaveOriginal('LICENSE.txt');
  SaveOriginal('ffmpeg\LICENSE.txt');
  UpdatingFiles := True;
  Log('OPvid: rollback copies verified');
end;

function ProbeExecutable(const Name: String): Boolean;
var
  Code: Integer;
begin
  Result := Exec(RegisteredDir + '\' + Name, '--opvid-update-probe {#Version}',
    RegisteredDir, SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
  Log('OPvid: ' + Name + ' probe result ' + IntToStr(Code));
end;

procedure ProbeUpdate;
var
  I: Integer;
  Path: String;
begin
  if not UpdatingFiles then Exit;
  for I := 0 to GetArrayLength(NewFiles) - 1 do begin
    Path := RegisteredDir + '\' + NewFiles[I];
    if not IsPlain(Path, False) or (CompareText(GetSHA256OfFile(Path), NewHashes[I]) <> 0) then begin
      Log('OPvid: invalid installed file ' + NewFiles[I]);
      Exit;
    end;
  end;
  if not ProbeExecutable('opvid2.exe') then Exit;
  if KeepMCP and not ProbeExecutable('opvid2-mcp.exe') then Exit;
  if IsPlain(WorkDir, True) and SaveStringToFile(WorkDir + '\verified', '1', False) then
    Log('OPvid: update verified');
end;

function RestoreOriginal(I: Integer): Boolean;
var
  Saved, Path: String;
begin
  Saved := WorkDir + '\rollback\' + SavedFiles[I];
  Path := RegisteredDir + '\' + SavedFiles[I];
  Result := False;
  if not PlainFolders(ExtractFileDir(Saved)) or not IsPlain(Saved, False) or
     not PlainFolders(ExtractFileDir(Path)) or (GetSHA256OfFile(Saved) <> SavedHashes[I]) then Exit;
  if FileExists(Path) then begin
    if not IsPlain(Path, False) then Exit;
    if GetSHA256OfFile(Path) = SavedHashes[I] then begin Result := True; Exit; end;
  end;
  Result := ForceDirectories(ExtractFileDir(Path)) and CopyFile(Saved, Path, False) and
    (GetSHA256OfFile(Path) = SavedHashes[I]);
end;

function RestoreUpdate: Boolean;
var
  I: Integer;
begin
  Result := True;
  for I := 0 to GetArrayLength(SavedFiles) - 1 do
  try
    if not RestoreOriginal(I) then Result := False;
  except
    Result := False;
  end;
  if Result then Log('OPvid: previous binaries restored and verified');
end;
