# Official standalone Windows x64 releases. No system Python or PATH changes.
param([ValidateSet('debug','release')][string]$Build='debug')
$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot "../target/$Build/download"))
$cache = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../target/qa06/setup'))
New-Item -ItemType Directory -Force -Path $root,$cache | Out-Null

# SHA-256 from the release assets at github.com/yt-dlp/yt-dlp and github.com/denoland/deno.
$ytVersion = '2026.12.12'
$ytHash = '4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6'
$denoVersion = '2.9.10'
$zipHash = 'a450f28de01bcad49005eb4a1963883e871c19a0a1f642292882e5d079f3482d'

function Confirm-DownloadFile([string]$Path,[string]$Hash) {
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Hash) {
        throw "Unexpected SHA-256. Refusing to use or replace $Path"
    }
}

function Get-DownloadAsset([string]$Url,[string]$Hash,[string]$Path) {
    if (Test-Path -LiteralPath $Path) {
        Confirm-DownloadFile $Path $Hash
        return
    }
    $partial = Join-Path $cache "$([guid]::NewGuid()).part"
    Write-Output "Downloading $Url"
    curl.exe -q --fail --silent --show-error --location --proto '=https' --retry 2 --connect-timeout 20 --max-time 600 -o $partial $Url
    if ($LASTEXITCODE -ne 0) { throw "Download failed: $Url" }
    Confirm-DownloadFile $partial $Hash
    [IO.File]::Move($partial, $Path)
}

function Install-DownloadFile([string]$Source,[string]$Hash,[string]$Destination) {
    if (-not (Test-Path -LiteralPath $Destination)) {
        $stage = Join-Path $cache "$([guid]::NewGuid()).part"
        [IO.File]::Copy($Source, $stage)
        Confirm-DownloadFile $stage $Hash
        [IO.File]::Move($stage, $Destination)
    }
    Confirm-DownloadFile $Destination $Hash
}

$yt = Join-Path $cache "yt-dlp-$ytVersion.exe"
$zip = Join-Path $cache "deno-$denoVersion-x86_64-pc-windows-msvc.zip"
Get-DownloadAsset "https://github.com/yt-dlp/yt-dlp/releases/download/$ytVersion/yt-dlp.exe" $ytHash $yt
Get-DownloadAsset "https://github.com/denoland/deno/releases/download/v$denoVersion/deno-x86_64-pc-windows-msvc.zip" $zipHash $zip

# Read only deno.exe from the verified archive. Verify installed bytes on every run.
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::OpenRead($zip)
try {
    $entries = @($archive.Entries | Where-Object { $_.FullName -ceq 'deno.exe' })
    if ($entries.Count -ne 1) { throw "Unexpected package layout in $zip" }
    $entry = $entries[0]
    $stream = $entry.Open()
    try { $denoHash = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash }
    finally { $stream.Dispose() }
    $deno = Join-Path $root 'deno.exe'
    if (-not (Test-Path -LiteralPath $deno)) {
        $stage = Join-Path $cache "$([guid]::NewGuid()).part"
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $stage)
        Confirm-DownloadFile $stage $denoHash
        [IO.File]::Move($stage, $deno)
    }
    Confirm-DownloadFile $deno $denoHash
} finally {
    $archive.Dispose()
}
Install-DownloadFile $yt $ytHash (Join-Path $root 'yt-dlp.exe')
Write-Output "yt-dlp $ytVersion and Deno $denoVersion verified in $root"
