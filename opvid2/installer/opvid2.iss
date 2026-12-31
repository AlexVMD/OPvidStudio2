; Установщик OPvid Studio 2 для Windows x64. Собирается через scripts/build-installer.ps1.
; Загрузчик, FFmpeg и Whisper установщик скачивает с официальных адресов и сверяет по SHA-256.
; Модели и движки локального перевода пользователь выбирает отдельно в программе.
#ifndef Version
  #error Pass /DVersion
#endif
#ifndef Source
  #error Pass /DSource
#endif
#ifndef List
  #error Pass /DList
#endif
#define Name "OPvid Studio 2"

[Setup]
#ifdef PublicBuild
SignedUninstaller=yes
SignTool=opvid
#endif
; Не менять: по этому номеру Windows узнаёт прежнюю установку при обновлении.
AppId={{4C168509-3289-45F9-B65B-3B8DD868CCD5}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name} {#Version}
AppPublisher=OPvid Studio
VersionInfoVersion={#Version}
VersionInfoProductName={#Name}
VersionInfoDescription={#Name}
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; Программа хранит модели и обновления рядом с собой, поэтому ставится в папку пользователя без прав администратора.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#Name}
DisableDirPage=no
DisableProgramGroupPage=yes
DefaultGroupName={#Name}
UsePreviousAppDir=yes
UsePreviousSetupType=yes
UsePreviousTasks=yes
UninstallLogMode=append
SetupIconFile=..\assets\studio\opvid.ico
UninstallDisplayIcon={app}\opvid2.exe
UninstallDisplayName={#Name}
OutputBaseFilename=OPvid-Studio-{#Version}-Setup
DisableWelcomePage=no
WizardStyle=modern dark windows11 hidebevels
WizardBackColor=#211e1d
WizardImageFile=studio-wave.png
WizardSmallImageFile=studio-mark.png
WizardImageBackColor=#1e1b1a
WizardSmallImageBackColor=#211e1d
ShowComponentSizes=no
LanguageDetectionMethod=uilanguage
UsePreviousLanguage=no
ShowLanguageDialog=yes
CloseApplications=no
RestartApplications=no
Compression=lzma2/max
SolidCompression=yes
ArchiveExtraction=full

[Languages]
; When Windows has no matching UI language Inno selects the first entry.
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"

[LangOptions]
WelcomeFontName=Segoe UI
WelcomeFontSize=17

[Messages]
ru.SelectLanguageTitle=OPvid Studio  ·  Язык установки
en.SelectLanguageTitle=OPvid Studio  ·  Setup language
ru.SelectLanguageLabel=Язык мастера установки и удаления
en.SelectLanguageLabel=Language for installation and removal
ru.WelcomeLabel1=OPvid Studio 2
en.WelcomeLabel1=OPvid Studio 2
ru.WelcomeLabel2=Скачивайте видео, превращайте речь в текст и переводите субтитры.%n%nДля первой установки нужен интернет. Мастер скачает около 123 МБ и проверит целостность файлов.%n%nМодели и движки локального перевода можно будет выбрать в программе.
en.WelcomeLabel2=Download videos, transcribe speech and translate subtitles.%n%nThe first installation requires internet access. Setup will download about 123 MB and verify the files.%n%nYou can choose models and offline translation engines later in the app.
ru.WizardSelectDir=Папка программы
en.WizardSelectDir=Installation folder
ru.SelectDirDesc=Где установить OPvid Studio?
en.SelectDirDesc=Where should OPvid Studio be installed?
ru.SelectDirLabel3=Приложение будет доступно вашей учётной записи Windows.
en.SelectDirLabel3=OPvid Studio will be available to your Windows account.
ru.SelectDirBrowseLabel=Компоненты, архивы и модели загружаются на выбранный диск. Выберите папку, в которую вы можете записывать файлы.
en.SelectDirBrowseLabel=Components, archives and models download to the selected drive. Choose a folder you can write to.
ru.WizardSelectComponents=Компоненты
en.WizardSelectComponents=Components
ru.SelectComponentsDesc=Что установить вместе с OPvid Studio?
en.SelectComponentsDesc=What would you like to include with OPvid Studio?
ru.SelectComponentsLabel2=В скобках указан объём загрузки при первой установке. При обновлении мастер пропустит файлы, которые уже прошли проверку.
en.SelectComponentsLabel2=Download sizes are for a first installation. When updating, Setup skips files that already match the verified versions.
ru.WizardSelectTasks=Ярлыки
en.WizardSelectTasks=Shortcuts
ru.SelectTasksDesc=Откуда запускать OPvid Studio?
en.SelectTasksDesc=Where would you like to launch OPvid Studio?
ru.SelectTasksLabel2=Мастер добавит OPvid Studio в меню «Пуск». Можно также создать ярлык на рабочем столе.
en.SelectTasksLabel2=Setup will add OPvid Studio to the Start menu. You can also create a desktop shortcut.
ru.WizardReady=Проверьте параметры
en.WizardReady=Review your choices
ru.ReadyLabel1=Всё готово к установке OPvid Studio.
en.ReadyLabel1=OPvid Studio is ready to install.
ru.ReadyLabel2a=Нажмите «Установить», чтобы скачать и установить выбранные компоненты.
en.ReadyLabel2a=Click Install to download and install the selected components.
ru.WizardInstalling=Установка OPvid Studio
en.WizardInstalling=Installing OPvid Studio
ru.FinishedHeadingLabel=OPvid Studio установлена
en.FinishedHeadingLabel=OPvid Studio is installed
ru.FinishedLabel=Для начала вставьте ссылку или перетащите видео, аудио или текстовый файл в окно программы.
en.FinishedLabel=To get started, paste a link or drag a video, audio or text file into the app.
ru.ClickFinish=Язык интерфейса можно изменить в настройках.
en.ClickFinish=You can change the app language in Settings.
ru.UninstallAppFullTitle=Удаление — %1
en.UninstallAppFullTitle=Uninstall — %1
ru.ConfirmUninstall=Удалить %1 и выбранные данные с этого компьютера?
en.ConfirmUninstall=Remove %1 and the selected data from this computer?
ru.WizardUninstalling=Удаление OPvid Studio
en.WizardUninstalling=Removing OPvid Studio

[CustomMessages]
ru.TypeStandard=Обычная
en.TypeStandard=Standard
ru.TypeCustom=Выборочная
en.TypeCustom=Custom
ru.CompMain=OPvid Studio и основные компоненты (≈123 МБ)
en.CompMain=OPvid Studio and essential tools (≈123 MB)
ru.CompGpu=Ускорение распознавания на NVIDIA (ещё ≈736 МБ)
en.CompGpu=NVIDIA acceleration for transcription (≈736 MB extra)
ru.CompMcp=Сервер MCP для подключения ИИ-ассистентов
en.CompMcp=MCP server for AI assistants
ru.Models=Модели и движки локального перевода устанавливаются отдельно в OPvid Studio.
en.Models=Models and offline translation engines are installed separately in OPvid Studio.
ru.LoadTitle=Скачивание компонентов
en.LoadTitle=Downloading components
ru.LoadText=Проверяем контрольную сумму SHA-256 каждого файла.
en.LoadText=Setup checks each file against its SHA-256 checksum.
ru.UnpackTitle=Распаковка компонентов
en.UnpackTitle=Unpacking components
ru.UnpackText=Подготавливаем инструменты для работы с видео и звуком.
en.UnpackText=Preparing the video and audio tools.
ru.LoadFailed=Не удалось подготовить компоненты. Проверьте подключение к интернету и нажмите «Установить» ещё раз. Уже скачанное сохранится.
en.LoadFailed=Could not prepare the components. Check the internet connection and press Install again. Files already downloaded are kept.
ru.StageFailed=Не удалось создать временную папку в каталоге установки. Проверьте права на запись.
en.StageFailed=Cannot create a working folder in the installation directory. Check write access.
ru.NoSpace=Для установки на выбранном диске требуется не менее %1 МБ свободного места.
en.NoSpace=Setup requires at least %1 MB of free space on the selected drive.
ru.Running=OPvid Studio 2 сейчас открыта. Закройте программу и повторите удаление.
en.Running=OPvid Studio 2 is running. Close it and start the removal again.
#include "uninstall-messages.iss"

[Types]
Name: "standard"; Description: "{cm:TypeStandard}"
Name: "custom"; Description: "{cm:TypeCustom}"; Flags: iscustom

[Components]
Name: "main"; Description: "{cm:CompMain}"; Types: standard custom; ExtraDiskSpaceRequired: 408944640; Flags: fixed
Name: "gpu"; Description: "{cm:CompGpu}"; ExtraDiskSpaceRequired: 1323791872; Check: HasNvidia
Name: "mcp"; Description: "{cm:CompMcp}"; Types: standard

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[InstallDelete]
; Отдельный значок был только в установщике 2.0.0, теперь он внутри программы.
Type: files; Name: "{app}\opvid.ico"; Check: ManualRepair
; При повторной установке без компонента его прежние файлы убираются.
Type: files; Name: "{app}\opvid2-mcp.exe"; Components: not mcp; Check: ManualRepair
#include "remove-cuda.iss"

[Files]
; Download directly into the selected installation directory. Verify each archive before extracting it.
Source: "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.exe"; DestName: "yt-dlp.exe"; DestDir: "{app}\download"; Hash: "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6"; ExternalSize: 23676803; Components: main; Check: Fetched('yt'); Flags: external download ignoreversion
Source: "https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip"; DestName: "deno.zip"; DestDir: "{code:StageDir}"; Hash: "a450f28de01bcad49005eb4a1963883e871c19a0a1f642292882e5d079f3482d"; ExternalSize: 44231544; Components: main; Check: Fetched('deno'); Flags: external download ignoreversion deleteafterinstall; AfterInstall: UnpackComponent('deno')
Source: "https://github.com/GyanD/codexffmpeg/releases/download/2022-06-01-git-c6364b711b/ffmpeg-2022-06-01-git-c6364b711b-full_build.7z"; DestName: "ffmpeg.7z"; DestDir: "{code:StageDir}"; Hash: "fc7fd1375dd3c71a1da80e5b476d602bae510846f1ab78ac775f2c1c6481265d"; ExternalSize: 46271376; Components: main; Check: Fetched('ffmpeg'); Flags: external download ignoreversion deleteafterinstall; AfterInstall: UnpackComponent('ffmpeg')
Source: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip"; DestName: "whisper-cpu.zip"; DestDir: "{code:StageDir}"; Hash: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b"; ExternalSize: 9168428; Components: main; Check: Fetched('cpu'); Flags: external download ignoreversion deleteafterinstall; AfterInstall: UnpackComponent('cpu')
Source: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-win-cuda-12.4.0-x64.zip"; DestName: "whisper-cuda.zip"; DestDir: "{code:StageDir}"; Hash: "34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039"; ExternalSize: 735571214; Components: gpu; Check: Fetched('cuda'); Flags: external download ignoreversion deleteafterinstall; AfterInstall: UnpackComponent('cuda')
Source: "{#Source}\opvid2.exe"; DestDir: "{app}"; Components: main; Flags: ignoreversion
Source: "{#Source}\*.dll"; DestDir: "{app}"; Components: main; Flags: ignoreversion
Source: "{#Source}\TinyASR-*.txt"; DestDir: "{app}"; Components: main; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Components: main; Flags: ignoreversion
Source: "THIRD-PARTY.txt"; DestDir: "{app}"; Components: main; Flags: ignoreversion
; Библиотеки Microsoft нужны каждому движку рядом с ним. В пакете они лежат один раз.
Source: "{#Source}\*.dll"; DestDir: "{app}\speech\cpu"; Components: main; Flags: ignoreversion
Source: "{#Source}\speech\cpu\vcomp140.dll"; DestDir: "{app}\speech\cpu"; Components: main; Flags: ignoreversion
Source: "{#Source}\*.dll"; DestDir: "{app}\tools\argos"; Components: main; Flags: ignoreversion
Source: "{#Source}\*.dll"; DestDir: "{app}\tools\gemma\b13810"; Components: main; Flags: ignoreversion
Source: "{#Source}\tools\argos\ct2-bridge.exe"; DestDir: "{app}\tools\argos"; Components: main; Flags: ignoreversion
Source: "{#Source}\*.dll"; DestDir: "{app}\speech\cuda"; Components: gpu; Flags: ignoreversion
Source: "{#Source}\speech\cpu\vcomp140.dll"; DestDir: "{app}\speech\cuda"; Components: gpu; Flags: ignoreversion
Source: "{#Source}\opvid2-mcp.exe"; DestDir: "{app}"; Components: mcp; Flags: ignoreversion
Source: "FFMPEG-LICENSE.txt"; DestDir: "{app}\ffmpeg"; DestName: "LICENSE.txt"; Components: main; Flags: ignoreversion
Source: "{#List}"; DestName: "components.txt"; Flags: dontcopy
; Скачанное. Место для него учтено в [Components]: файлы с условием Inno Setup в расчёт не берёт.
Source: "{code:StageDir}\deno\deno.exe"; DestDir: "{app}\download"; ExternalSize: 101156128; Components: main; Check: Fetched('deno'); Flags: external ignoreversion
Source: "{code:StageDir}\ffmpeg\ffmpeg.exe"; DestDir: "{app}\ffmpeg"; ExternalSize: 126500000; Components: main; Check: Fetched('ffmpeg'); Flags: external ignoreversion
Source: "{code:StageDir}\ffmpeg\ffprobe.exe"; DestDir: "{app}\ffmpeg"; ExternalSize: 126400000; Components: main; Check: Fetched('ffmpeg'); Flags: external ignoreversion
Source: "{code:StageDir}\cpu\ggml*.dll"; DestDir: "{app}\speech\cpu"; ExternalSize: 9866752; Components: main; Check: Fetched('cpu'); Flags: external ignoreversion
Source: "{code:StageDir}\cpu\whisper-cli.exe"; DestDir: "{app}\speech\cpu"; ExternalSize: 500736; Components: main; Check: Fetched('cpu'); Flags: external ignoreversion
Source: "{code:StageDir}\cpu\whisper.dll"; DestDir: "{app}\speech\cpu"; ExternalSize: 1315840; Components: main; Check: Fetched('cpu'); Flags: external ignoreversion
Source: "{code:StageDir}\cpu\SDL2.dll"; DestDir: "{app}\speech\cpu"; ExternalSize: 2500096; Components: main; Check: Fetched('cpu'); Flags: external ignoreversion
Source: "{code:StageDir}\cpu\parakeet.dll"; DestDir: "{app}\speech\cpu"; ExternalSize: 579072; Components: main; Check: Fetched('cpu'); Flags: external ignoreversion
Source: "{code:StageDir}\cpu\llama.dll"; DestDir: "{app}\speech\cpu"; ExternalSize: 3212288; Components: main; Check: Fetched('cpu'); Flags: external ignoreversion
Source: "{code:StageDir}\cuda\ggml*.dll"; DestDir: "{app}\speech\cuda"; ExternalSize: 691109888; Components: gpu; Check: Fetched('cuda'); Flags: external ignoreversion
Source: "{code:StageDir}\cuda\whisper-cli.exe"; DestDir: "{app}\speech\cuda"; ExternalSize: 491008; Components: gpu; Check: Fetched('cuda'); Flags: external ignoreversion
Source: "{code:StageDir}\cuda\whisper.dll"; DestDir: "{app}\speech\cuda"; ExternalSize: 1313792; Components: gpu; Check: Fetched('cuda'); Flags: external ignoreversion
Source: "{code:StageDir}\cuda\SDL2.dll"; DestDir: "{app}\speech\cuda"; ExternalSize: 2500096; Components: gpu; Check: Fetched('cuda'); Flags: external ignoreversion
Source: "{code:StageDir}\cuda\parakeet.dll"; DestDir: "{app}\speech\cuda"; ExternalSize: 571904; Components: gpu; Check: Fetched('cuda'); Flags: external ignoreversion
Source: "{code:StageDir}\cuda\llama.dll"; DestDir: "{app}\speech\cuda"; ExternalSize: 3228672; Components: gpu; Check: Fetched('cuda'); Flags: external ignoreversion
Source: "{code:StageDir}\cuda\cublas64_12.dll"; DestDir: "{app}\speech\cuda"; ExternalSize: 100033536; Components: gpu; Check: Fetched('cuda'); Flags: external ignoreversion
Source: "{code:StageDir}\cuda\cublasLt64_12.dll"; DestDir: "{app}\speech\cuda"; ExternalSize: 473551360; Components: gpu; Check: Fetched('cuda'); Flags: external ignoreversion
Source: "{code:StageDir}\cuda\cudart64_12.dll"; DestDir: "{app}\speech\cuda"; ExternalSize: 553984; Components: gpu; Check: Fetched('cuda'); Flags: external ignoreversion
Source: "{code:StageDir}\cuda\nvblas64_12.dll"; DestDir: "{app}\speech\cuda"; ExternalSize: 331776; Components: gpu; Check: Fetched('cuda'); Flags: external ignoreversion
Source: "{code:StageDir}\cuda\nvrtc-builtins64_124.dll"; DestDir: "{app}\speech\cuda"; ExternalSize: 5367808; Components: gpu; Check: Fetched('cuda'); Flags: external ignoreversion
Source: "{code:StageDir}\cuda\nvrtc64_120_0.dll"; DestDir: "{app}\speech\cuda"; ExternalSize: 44738048; Components: gpu; Check: Fetched('cuda'); Flags: external ignoreversion
; Last payload, then a required file only produced by a successful probe. Inno catches
; AfterInstall exceptions, so raising an exception in ProbeUpdate alone is not enough.
Source: "{#Notices}"; DestDir: "{app}"; DestName: "THIRD-PARTY-LICENSES.txt"; Components: main; Flags: ignoreversion; AfterInstall: ProbeUpdate
Source: "{code:StageDir}\verified"; DestDir: "{code:StageDir}"; DestName: "accepted"; ExternalSize: 1; Check: IsUpdate; Flags: external ignoreversion deleteafterinstall

[Dirs]
Name: "{app}\speech\models"; Components: main; Flags: uninsneveruninstall

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\opvid2.exe"; Check: not IsUpdate
Name: "{autodesktop}\{#Name}"; Filename: "{app}\opvid2.exe"; Tasks: desktopicon; Check: not IsUpdate

[Run]
Filename: "{app}\opvid2.exe"; Description: "{cm:LaunchProgram,{#Name}}"; Check: not IsUpdate; Flags: nowait postinstall skipifsilent

[Code]
var
  UpdateRequested, KeepGPU, KeepMCP, KeepDesktop: Boolean;
  Inventory: TArrayOfString;

function IsUpdate: Boolean;
begin
  Result := UpdateRequested;
end;

function HasNvidia: Boolean;
begin
  if IsUpdate then Result := KeepGPU
  else Result := FileExists(ExpandConstant('{sys}\nvcuda.dll'));
end;

{ Папка уже установлена этим установщиком. Чужую папку он не чистит. }
function Installed: Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\unins000.exe')) and
    FileExists(ExpandConstant('{app}\opvid2.exe'));
end;

function ManualRepair: Boolean;
begin
  Result := not IsUpdate and Installed;
end;

var
  WorkDir: String;
  Taken: String;

function Fetched(const Pack: String): Boolean;
begin
  Result := Pos('|' + Pack + '|', Taken) > 0;
end;

{ При обновлении не скачивать то, что уже стоит и совпадает по SHA-256. }
function Ready(const Pack: String): Boolean;
var
  I, Mark: Integer;
  Line, Path: String;
begin
  Result := False;
  if not Installed then
    Exit;
  for I := 0 to GetArrayLength(Inventory) - 1 do
  begin
    Line := Inventory[I];
    if Pos(Pack + '|', Line) <> 1 then
      Continue;
    Delete(Line, 1, Length(Pack) + 1);
    Mark := Pos('|', Line);
    Path := ExpandConstant('{app}\') + Copy(Line, Mark + 1, Length(Line));
    Result := FileExists(Path);
    if Result then
    try
      Result := CompareText(GetSHA256OfFile(Path), Copy(Line, 1, Mark - 1)) = 0;
    except
      Result := False;
    end;
    if not Result then
      Exit;
  end;
end;

function IsPlain(const Path: String; Directory: Boolean): Boolean;
var
  Info: TFindRec;
begin
  Result := FindFirst(Path, Info);
  if Result then
  try
    Result := ((Info.Attributes and $400) = 0) and
      (((Info.Attributes and FILE_ATTRIBUTE_DIRECTORY) <> 0) = Directory);
  finally
    FindClose(Info);
  end;
end;

function StageDir(Param: String): String;
begin
  Result := ExpandConstant('{app}\.opvid-') + ExtractFileName(ExpandConstant('{tmp}'));
end;

function Locked(const Path: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if not FileExists(Path) then
    Exit;
  try
    Stream := TFileStream.Create(Path, fmOpenReadWrite or fmShareExclusive);
    Stream.Free;
  except
    Result := True;
  end;
end;

#include "update.iss"

procedure CleanupStage;
begin
  { Never clean a pre-existing folder or follow a replacement junction. }
  if (WorkDir <> '') and (WorkDir = StageDir('')) and IsPlain(WorkDir, True) then
    if DelTree(WorkDir, True, True, True) then WorkDir := '';
end;

procedure CurStepChanged(Step: TSetupStep);
var
  Dir: String;
begin
  if Step = ssPostInstall then begin
    UpdateCommitted := True;
    CleanupStage;
  end;
  if Step <> ssInstall then Exit;
  if not IsUpdate and ((Taken = '|') or (Taken = '|yt|')) then Exit;
  Dir := StageDir('');
  if not ForceDirectories(ExpandConstant('{app}')) or not CreateDir(Dir) then
    RaiseException(CustomMessage('StageFailed'));
  WorkDir := Dir;
  Log('Component staging: ' + WorkDir);
  if IsUpdate then StartUpdate;
end;

procedure DeinitializeSetup;
begin
  if UpdatingFiles and not UpdateCommitted and not RestoreUpdate then begin
    Log('OPvid: incomplete rollback, keeping backup in ' + WorkDir);
    Exit;
  end;
  CleanupStage;
end;

procedure UnpackComponent(const Pack: String);
begin
  if (WorkDir = '') or not IsPlain(WorkDir, True) then
    RaiseException(CustomMessage('StageFailed'));
  WizardForm.StatusLabel.Caption := CustomMessage('UnpackTitle');
  ExtractArchive(WorkDir + '\' + ExtractFileName(CurrentFileName), WorkDir + '\' + Pack, '', False, nil);
end;

{ Repeat the waveform from the welcome artwork in Setup and Uninstall.
  Draw from logical coordinates so that removal needs no on-disk art files. }
procedure StudioSignature(F: TSetupForm; X, Y: Integer);
var
  Wave: TBitmapImage;
  Brand: TNewStaticText;
  I, H, L, R, Mid: Integer;
begin
  Wave := TBitmapImage.Create(F);
  Wave.Parent := F;
  Wave.AutoSize := False;
  Wave.SetBounds(X, Y - ScaleY(10), ScaleX(33), ScaleY(20));
  Wave.Bitmap.Width := Wave.Width;
  Wave.Bitmap.Height := Wave.Height;
  Mid := Wave.Height div 2;
  with Wave.Bitmap.Canvas do begin
    Brush.Color := $1D1E21;
    Pen.Style := psClear;
    Rectangle(0, 0, Wave.Width + 1, Wave.Height + 1);
    Brush.Color := $168AFF;
    for I := 0 to 7 do begin
      case I of
        1, 6: H := 4;
        2: H := 7;
        3: H := 5;
        4: H := 9;
        5: H := 6;
      else
        H := 2;
      end;
      H := ScaleY(H);
      L := ScaleX(I * 4);
      R := ScaleX(I * 4 + 2);
      Rectangle(L, Mid - H, R, Mid + H);
    end;
  end;
  Brand := TNewStaticText.Create(F);
  Brand.Parent := F;
  Brand.Font.Style := [fsBold];
  Brand.Caption := 'OPvid Studio   ·   {#Version}';
  Brand.Left := X + ScaleX(41);
  Brand.Top := Y - Brand.Height div 2;
end;

procedure InitializeWizard;
begin
  ExtractTemporaryFile('components.txt');
  if not LoadStringsFromFile(ExpandConstant('{tmp}\components.txt'), Inventory) then Abort;
  StudioSignature(WizardForm, ScaleX(16), WizardForm.NextButton.Top + WizardForm.NextButton.Height div 2);
end;

procedure Need(const Pack: String);
begin
  if Ready(Pack) then Log('Already installed: ' + Pack)
  else Taken := Taken + Pack + '|';
end;

{ Reserve room for compressed files, extracted files and the installed copies
  on the target volume. No runtime packages go into the Windows temp folder. }
function NextButtonClick(Page: Integer): Boolean;
var
  Free, Total: Int64;
  Mb: Integer;
  Path: String;
begin
  Result := True;
  if Page <> wpReady then Exit;
  if IsUpdate then begin
    Result := ApplyUpdateChoices;
    if not Result then Exit;
  end;
  Taken := '|';
  Need('yt');
  Need('deno');
  Need('ffmpeg');
  Need('cpu');
  if WizardIsComponentSelected('gpu') then Need('cuda');
  Mb := 64;
  if IsUpdate then Mb := Mb + 128;
  if Fetched('yt') then Mb := Mb + 25;
  if Fetched('deno') then Mb := Mb + 250;
  if Fetched('ffmpeg') then Mb := Mb + 700;
  if Fetched('cpu') then Mb := Mb + 80;
  if Fetched('cuda') then Mb := Mb + 3450;
  Path := ExpandConstant('{app}');
  while not DirExists(Path) and (ExtractFileDir(Path) <> Path) do
    Path := ExtractFileDir(Path);
  if GetSpaceOnDisk64(Path, Free, Total) and (Free div 1048576 < Mb) then
  begin
    Result := False;
    SuppressibleMsgBox(FmtMessage(CustomMessage('NoSpace'), [IntToStr(Mb)]), mbError, MB_OK, IDOK);
  end;
end;

function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo,
  MemoComponentsInfo, MemoGroupInfo, MemoTasksInfo: String): String;
begin
  Result := MemoDirInfo + NewLine + NewLine + MemoTypeInfo + NewLine + NewLine + MemoComponentsInfo;
  if MemoTasksInfo <> '' then
    Result := Result + NewLine + NewLine + MemoTasksInfo;
  Result := Result + NewLine + NewLine + CustomMessage('Models');
end;

#include "uninstall.iss"
