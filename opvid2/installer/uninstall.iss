{ Only clean the standard per-user profile and OPvid-owned files. No shell commands. }
var
  ModelBox, ProfileBox, AuthBox: TNewCheckBox;
  DeleteModels, DeleteProfile, DeleteAuth, Incomplete: Boolean;

function ProfileDir: String;
begin
  Result := ExpandConstant('{localappdata}\OPvid Studio 2');
end;

procedure ChooseAll(Sender: TObject);
begin
  ModelBox.Checked := True;
  ProfileBox.Checked := True;
  AuthBox.Checked := True;
end;

function OptionBox(F: TSetupForm; Y: Integer; Key: String): TNewCheckBox;
begin
  Result := TNewCheckBox.Create(F);
  Result.Parent := F;
  Result.SetBounds(ScaleX(26), ScaleY(Y), ScaleX(452), ScaleY(23));
  Result.Caption := CustomMessage(Key);
end;

function ActionButton(F: TSetupForm; X, W: Integer; Key: String): TNewButton;
begin
  Result := TNewButton.Create(F);
  Result.Parent := F;
  Result.SetBounds(ScaleX(X), ScaleY(324), ScaleX(W), ScaleY(30));
  Result.Caption := CustomMessage(Key);
end;

function AskCleanup: Boolean;
var
  F: TSetupForm;
  Heading, Warning, Info: TNewStaticText;
  Main: TNewCheckBox;
  AllButton, NextButton, CancelButton: TNewButton;
begin
  F := CreateCustomForm(504, 378, False, True);
  try
    F.Caption := CustomMessage('CleanTitle');
    F.Position := poScreenCenter;
    StudioSignature(F, ScaleX(26), ScaleY(28));
    Heading := TNewStaticText.Create(F);
    Heading.Parent := F;
    Heading.Left := ScaleX(26);
    Heading.Top := ScaleY(55);
    Heading.Font.Size := 14;
    Heading.Font.Style := [fsBold];
    Heading.Caption := CustomMessage('ChooseData');
    Main := OptionBox(F, 94, 'ProgramFiles');
    Main.Checked := True;
    Main.Enabled := False;
    ModelBox := OptionBox(F, 126, 'CleanModels');
    ProfileBox := OptionBox(F, 158, 'CleanProfile');
    AuthBox := OptionBox(F, 190, 'CleanAuth');
    Warning := TNewStaticText.Create(F);
    Warning.Parent := F;
    Warning.Left := ScaleX(26);
    Warning.Top := ScaleY(231);
    Warning.Font.Style := [fsBold];
    Warning.Caption := CustomMessage('RemoveWarning');
    Info := TNewStaticText.Create(F);
    Info.Parent := F;
    Info.AutoSize := False;
    Info.WordWrap := True;
    Info.SetBounds(ScaleX(26), ScaleY(255), ScaleX(452), ScaleY(62));
    Info.Caption := CustomMessage('KeepData');
    AllButton := ActionButton(F, 26, 120, 'ChooseAll');
    AllButton.OnClick := @ChooseAll;
    NextButton := ActionButton(F, 274, 96, 'ContinueRemove');
    NextButton.ModalResult := mrOK;
    NextButton.Default := True;
    CancelButton := ActionButton(F, 382, 96, 'CancelRemove');
    CancelButton.Cancel := True;
    CancelButton.ModalResult := mrCancel;
    Result := F.ShowModal = mrOK;
    if Result then begin
      DeleteModels := ModelBox.Checked;
      DeleteProfile := ProfileBox.Checked;
      DeleteAuth := AuthBox.Checked;
    end;
  finally
    F.Free;
  end;
end;

function InitializeUninstall: Boolean;
begin
  Result := not (Locked(ExpandConstant('{app}\opvid2.exe')) or
    Locked(ExpandConstant('{app}\opvid2-mcp.exe')));
  if not Result then begin
    SuppressibleMsgBox(CustomMessage('Running'), mbError, MB_OK, IDOK);
    Exit;
  end;
  { Silent uninstall never opts in, even with /SUPPRESSMSGBOXES. }
  if not UninstallSilent then Result := AskCleanup;
  if Result and (DeleteProfile or DeleteAuth) and
     IsPlain(ProfileDir, True) and (Locked(ProfileDir + '\profile.lock') or
     Locked(ProfileDir + '\mcp-worker.lock') or Locked(ProfileDir + '\mcp-execution.lock')) then
  begin
    Result := False;
    SuppressibleMsgBox(CustomMessage('Running'), mbError, MB_OK, IDOK);
  end;
end;

procedure DropFile(const Path: String);
begin
  if FileExists(Path) then begin
    if not IsPlain(Path, False) then Incomplete := True
    else if not DeleteFile(Path) then Incomplete := True;
  end;
end;

{ Model validation creates zero-byte markers beside the exact catalog files. }
procedure DropMarker(const Path: String);
var
  F: TFindRec;
  Empty: Boolean;
begin
  if not FindFirst(Path, F) then Exit;
  try
    Empty := (F.SizeHigh = 0) and (F.SizeLow = 0);
  finally
    FindClose(F);
  end;
  if Empty then DropFile(Path);
end;

{ Fixed file names, with all ancestors checked before descending. }
procedure DropManaged(const Folder, Names: String; Partials, Markers: Boolean);
var
  Rest, Item: String;
  I: Integer;
begin
  if not DirExists(Folder) then Exit;
  if not IsPlain(Folder, True) then begin Incomplete := True; Exit; end;
  Rest := Names + '|';
  while Rest <> '' do begin
    I := Pos('|', Rest);
    Item := Copy(Rest, 1, I - 1);
    Delete(Rest, 1, I);
    DropFile(Folder + '\' + Item);
    if Partials then DropFile(Folder + '\' + Item + '.part');
    if Markers then DropMarker(Folder + '\' + Item + '.opvid-invalid');
  end;
end;

procedure DropList(const Folder, Names: String; Partials: Boolean);
begin
  DropManaged(Folder, Names, Partials, Partials);
end;

procedure DropDb(const Path: String);
begin
  DropFile(Path);
  DropFile(Path + '-wal');
  DropFile(Path + '-shm');
  DropFile(Path + '-journal');
end;

function ValidName(const S, Allowed: String; Len: Integer): Boolean;
var I: Integer;
begin
  Result := (Length(S) = Len) and (Len > 0);
  if not Result then Exit;
  for I := 1 to Len do
    if Pos(Copy(S,I,1), Allowed) = 0 then begin Result := False; Exit; end;
end;

procedure CleanBlocks(const Folder: String);
var
  F: TFindRec;
  N: String;
begin
  if FindFirst(Folder + '\*.json', F) then
  try
    repeat
      N := ChangeFileExt(F.Name, '');
      if ValidName(N, '0123456789', Length(N)) and (F.Name = N + '.json') then
        DropFile(Folder + '\' + F.Name);
    until not FindNext(F);
  finally
    FindClose(F);
  end;
end;

{ Hash-named translation checkpoints and update slots. Never recurse into unknown content. }
procedure CleanSlots(const Root: String; Updates: Boolean);
var
  F: TFindRec;
  D: String;
begin
  if not IsPlain(Root, True) then Exit;
  if FindFirst(Root + '\*', F) then
  try
    repeat
      D := Root + '\' + F.Name;
      if ValidName(F.Name, '0123456789abcdef', 64) and IsPlain(D, True) then begin
        if Updates then
          DropList(D, 'opvid2.exe|yt-dlp.exe|deno.exe|ffmpeg.exe|ffprobe.exe|whisper-cli.exe|whisper.dll|ggml.dll|llama-server.exe|llama-server-impl.dll|llama-common.dll|ggml-base.dll|ggml-cuda.dll|cublasLt64_12.dll|mtmd.dll|llama.dll|cublas64_12.dll|cudart64_12.dll|ct2-bridge.exe|ctranslate2.dll|libiomp5md.dll', False)
        else CleanBlocks(D);
        RemoveDir(D);
      end;
    until not FindNext(F);
  finally
    FindClose(F);
  end;
  RemoveDir(Root);
end;

procedure CleanQwen(const Root: String);
var
  F: TFindRec;
  D, Prefix: String;
begin
  Prefix := '.opvid2-qwen-';
  if FindFirst(Root + '\' + Prefix + '*', F) then
  try
    repeat
      D := Root + '\' + F.Name;
      if ValidName(Copy(F.Name, Length(Prefix)+1, 256),
        'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789', 16) and IsPlain(D, True) then begin
        DropList(D, 'subscription_credentials.json|settings.json', False);
        RemoveDir(D);
      end;
    until not FindNext(F);
  finally
    FindClose(F);
  end;
end;

procedure CleanUserData;
var
  Root: String;
begin
  if not (DeleteProfile or DeleteAuth) then Exit;
  Root := ProfileDir;
  if not DirExists(Root) then Exit;
  if not IsPlain(Root, True) then begin Incomplete := True; Exit; end;
  if DeleteProfile then begin
    DropDb(Root + '\profile.sqlite3');
    DropDb(Root + '\mcp-jobs.sqlite3');
    DropList(Root, 'profile.lock|mcp.host|mcp.json|mcp-worker.lock|mcp-execution.lock|updates.auto|ui-language|translation.instruction.dpapi', False);
    DropList(Root, 'updates.skip|updates.cache|updates.release|updates.result', False);
    DropList(Root + '\updates.backup', 'profile.sqlite3|marker.json', False);
    if IsPlain(Root + '\updates.backup', True) then RemoveDir(Root + '\updates.backup');
    DropList(Root, 'openai.model-formats.json|openrouter.model-formats.json|polza.model-formats.json|deepseek.model-formats.json|qwen.model-formats.json', False);
    DropList(Root + '\codex', 'models_cache.json|version.json', False);
    if IsPlain(Root + '\codex', True) then RemoveDir(Root + '\codex');
    CleanSlots(Root + '\translations', False);
  end;
  if DeleteAuth then begin
    DropList(Root, 'openai.key.dpapi|openrouter.key.dpapi|polza.key.dpapi|deepseek.key.dpapi|qwen.session.dpapi', False);
    CleanQwen(Root);
    DropList(Root + '\codex', 'auth.json|auth.json.bak', False);
    if IsPlain(Root + '\codex', True) then RemoveDir(Root + '\codex');
  end;
  RemoveDir(Root);
end;

procedure CleanArgos(const Folder: String);
begin
  if not IsPlain(Folder, True) then Exit;
  DropManaged(Folder, 'sentencepiece.model|metadata.json', False, True);
  DropManaged(Folder + '\model', 'config.json|model.bin|shared_vocabulary.json', False, True);
  if IsPlain(Folder + '\model', True) then RemoveDir(Folder + '\model');
  RemoveDir(Folder);
end;

procedure CleanInstalledModels(const App: String);
var
  D: String;
begin
  if IsPlain(App + '\speech', True) then begin
    D := App + '\speech\models';
    DropList(D, 'ggml-small.bin|ggml-base.bin|ggml-small-q5_1.bin|ggml-tiny.bin|ggml-medium.bin|ggml-large-v3.bin|ggml-large-v3-q5_0.bin|ggml-large-v3-turbo.bin|ggml-large-v3-turbo-q5_0.bin|ggml-silero-v6.2.0.bin|en-ru-uk.tzf.gz|silero_vad.onnx.gz|tinylid.bin.gz|en-es-it-pt.tzf.gz|fr-de.tzf.gz|pl-cs-sk.tzf.gz|tr-az.tzf.gz|ja.tzf.gz', True);
    DropList(D, '.opvid-models.lock', False);
  end;
  if not IsPlain(App + '\tools', True) then Exit;
  if IsPlain(App + '\tools\gemma', True) then begin
    D := App + '\tools\gemma\models';
    DropList(D, 'gemma-4-E4B-it-Q4_0.gguf|gemma-4-26B-A4B-it-Q4_0.gguf', True);
    DropList(D, '.opvid-models.lock', False);
  end;
  D := App + '\tools\argos';
  if IsPlain(D, True) then begin
    DropList(D, '.opvid-models.lock|translate-en_ru-1_9.zip.part|translate-ru_en-1_9.zip.part', False);
    CleanArgos(D + '\translate-en_ru-1_9');
    CleanArgos(D + '\translate-ru_en-1_9');
  end;
end;

procedure RemoveEmpty(const Root, Child: String);
begin
  if IsPlain(Root, True) and IsPlain(Root + '\' + Child, True) then
    RemoveDir(Root + '\' + Child);
end;

{ Optional translation runtimes are components, not the user's model weights.
  Keep this list aligned with src/models/engines.rs. Never use directory wildcards. }
procedure CleanTranslationEngines(const Tools: String);
var
  D: String;
begin
  D := Tools + '\argos';
  if IsPlain(D, True) then begin
    DropList(D, '.opvid-models.lock|ctranslate2-4.8.1.whl.part', False);
    DropManaged(D, 'ctranslate2.dll|libiomp5md.dll', False, True);
  end;
  if not IsPlain(Tools + '\gemma', True) then Exit;
  D := Tools + '\gemma\b13810';
  if not IsPlain(D, True) then Exit;
  DropList(D, '.opvid-models.lock|cudart-llama-bin-win-cuda-12.4-x64.zip.part|llama-b13810-bin-win-cuda-12.4-x64.zip.part', False);
  DropManaged(D, 'cublas64_12.dll|cublasLt64_12.dll|cudart64_12.dll|ggml-base.dll|ggml-cuda.dll|ggml.dll|libomp.dll', False, True);
  DropManaged(D, 'ggml-cpu-alderlake.dll|ggml-cpu-cannonlake.dll|ggml-cpu-cascadelake.dll|ggml-cpu-cooperlake.dll|ggml-cpu-haswell.dll|ggml-cpu-icelake.dll|ggml-cpu-ivybridge.dll', False, True);
  DropManaged(D, 'ggml-cpu-piledriver.dll|ggml-cpu-sandybridge.dll|ggml-cpu-sapphirerapids.dll|ggml-cpu-skylakex.dll|ggml-cpu-sse42.dll|ggml-cpu-x64.dll|ggml-cpu-zen4.dll', False, True);
  DropManaged(D, 'llama-common.dll|llama-server-impl.dll|llama-server.exe|llama.dll|mtmd.dll', False, True);
  RemoveDir(D);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  App: String;
begin
  if Step <> usPostUninstall then Exit;
  App := ExpandConstant('{app}');
  if IsPlain(App, True) then begin
    DropList(App + '\.opvid2-updates', 'write.lock|state.json|pending.json|Setup.exe|update-helper.exe|vcruntime140.dll|update.lock', False);
    CleanSlots(App + '\.opvid2-updates', True);
    if DeleteModels then CleanInstalledModels(App);
    RemoveEmpty(App + '\speech', 'models');
    RemoveEmpty(App, 'speech');
    if IsPlain(App + '\tools', True) then begin
      CleanTranslationEngines(App + '\tools');
      RemoveEmpty(App + '\tools\gemma', 'models');
      RemoveEmpty(App + '\tools', 'gemma');
      RemoveEmpty(App + '\tools', 'argos');
      RemoveEmpty(App, 'tools');
    end;
    RemoveDir(App);
  end;
  CleanUserData;
  if Incomplete then
    SuppressibleMsgBox(CustomMessage('PartialCleanup'), mbError, MB_OK, IDOK);
end;
