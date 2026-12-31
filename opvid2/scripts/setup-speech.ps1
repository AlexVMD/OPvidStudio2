# Local development runtime, kept outside source control and installer payloads.
param(
    [switch]$Cuda,
    [ValidateSet('small','base','small-q5_1','tiny','medium','large-v3','large-v3-q5_0','large-v3-turbo','large-v3-turbo-q5_0')][string]$Model='small',
    [ValidateSet('debug','release')][string]$Build='debug'
)
$ErrorActionPreference = 'Stop'
$root = Join-Path $PSScriptRoot "../target/$Build/speech"
$cache = Join-Path $PSScriptRoot '../target/speech-downloads'
New-Item -ItemType Directory -Force -Path "$root/models",$cache | Out-Null

function Get-VerifiedSpeechFile([string]$Url,[string]$Hash,[string]$Destination) {
    if (Test-Path -LiteralPath $Destination) {
        if ((Get-FileHash -LiteralPath $Destination).Hash -eq $Hash) { return }
        throw "Existing file differs, refusing to overwrite: $Destination"
    }
    $partial = "$Destination.$([guid]::NewGuid()).part"
    Write-Output "Downloading $Url"
    curl.exe --fail --silent --show-error --location --proto '=https' --retry 2 --connect-timeout 20 --max-time 1200 -o $partial $Url
    if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $partial).Hash -ne $Hash) {
        throw "Download or SHA-256 verification failed: $Url"
    }
    Move-Item -LiteralPath $partial -Destination $Destination
}

function Install-SpeechEngine([string]$Backend,[string]$Name,[string]$Hash) {
    $zip = Join-Path $cache $Name
    Get-VerifiedSpeechFile "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/$Name" $Hash $zip
    if (Test-Path -LiteralPath "$root/$Backend/whisper-cli.exe") { return }
    $stage = Join-Path $cache ([guid]::NewGuid().ToString())
    Expand-Archive -LiteralPath $zip -DestinationPath $stage
    $cli = @(Get-ChildItem -LiteralPath $stage -File -Recurse -Filter whisper-cli.exe)
    if ($cli.Count -ne 1) { throw "Unexpected package layout in $Name" }
    if (Test-Path -LiteralPath "$root/$Backend") { throw "Incomplete runtime at $root/$Backend" }
    $bin = Join-Path $stage 'opvid-bin'
    New-Item -ItemType Directory -Path $bin | Out-Null
    Copy-Item -LiteralPath $cli[0].FullName -Destination $bin
    Get-ChildItem -LiteralPath $cli[0].DirectoryName -Filter '*.dll' -File | Copy-Item -Destination $bin
    Move-Item -LiteralPath $bin -Destination "$root/$Backend"
}
$models = @{
    'small'='1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b'
    'base'='60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe'
    'small-q5_1'='ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb'
    'tiny'='be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21'
    'medium'='6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208'
    'large-v3'='64d182b440b98d5203c4f9bd541544d84c605196c4f7b845dfa11fb23594d1e2'
    'large-v3-q5_0'='d75795ecff3f83b5faa89d1900604ad8c780abd5739fae406de19f23ecd98ad1'
    'large-v3-turbo'='1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69'
    'large-v3-turbo-q5_0'='394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2'
}
Install-SpeechEngine 'cpu' 'whisper-bin-x64.zip' 'ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b'
Get-VerifiedSpeechFile 'https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v6.2.0.bin' '2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987' "$root/models/ggml-silero-v6.2.0.bin"
Get-VerifiedSpeechFile "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-$Model.bin" $models[$Model] "$root/models/ggml-$Model.bin"
if ($Cuda) {
    Install-SpeechEngine 'cuda' 'whisper-bin-win-cuda-12.4.0-x64.zip' '34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039'
}
Write-Output "Speech runtime ready in $root"
