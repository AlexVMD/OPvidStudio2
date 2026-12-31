#requires -Version 7.0
# Build the native bridge against the pinned CTranslate2 libraries. Python is not required.
param([string]$DllDir)
$ErrorActionPreference = 'Stop'
$out = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../target/qa10/bridge'))

$archive = Join-Path $out 'ct2-4.8.1.zip'
$url = 'https://codeload.github.com/OpenNMT/CTranslate2/zip/refs/tags/v4.8.1'
$archiveHash = '616678877ABDEE5AE07049A653566EE6B614F2803868829860CB49B292FADF55'
$dlls = @{
    'ctranslate2.dll' = 'A26134C47079896FC046317A3AEA22A64DF6B63B8C51272748CD2CC406D8D668'
    'libiomp5md.dll' = '982233366B0AFCDA1E0F55A0B134097E35B779613F54DDB69E685E6CD06B755F'
}

function Confirm-Ct2Asset([string]$Path, [string]$Expected) {
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Expected) {
        throw "Unexpected SHA-256 for $Path"
    }
}

if (Get-Process -Name ct2-bridge -ErrorAction SilentlyContinue) {
    throw 'Stop the running QA bridge before rebuilding it.'
}
$vswhere = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio/Installer/vswhere.exe'
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vs) { throw 'MSVC x64 build tools are required.' }
$vcvars = Join-Path $vs 'VC\Auxiliary\Build\vcvars64.bat'
New-Item -ItemType Directory -Force -Path $out | Out-Null
if (-not (Test-Path -LiteralPath $archive)) {
    $partial = Join-Path $out "$([guid]::NewGuid()).part"
    curl.exe -q --fail --silent --show-error --location --proto '=https' --retry 2 --connect-timeout 20 --max-time 180 -o $partial $url
    if ($LASTEXITCODE -ne 0) { throw 'Cannot download CTranslate2 source headers.' }
    Confirm-Ct2Asset $partial $archiveHash
    [IO.File]::Move($partial, $archive)
}
Confirm-Ct2Asset $archive $archiveHash
tar.exe -xf $archive -C $out CTranslate2-4.8.1/include CTranslate2-4.8.1/LICENSE
if ($LASTEXITCODE -ne 0) { throw 'Cannot extract CTranslate2 headers.' }
if (!$DllDir) {
    $wheel = (Get-Content -Raw "$PSScriptRoot/../installer/components.json" | ConvertFrom-Json).downloads | Where-Object id -eq 'ct2'
    $zip = Join-Path $out 'ct2-runtime.whl'
    if (!(Test-Path -LiteralPath $zip)) {Invoke-WebRequest -Uri $wheel.url -OutFile $zip}
    Confirm-Ct2Asset $zip $wheel.sha256
    $dllDir = Join-Path $out 'ctranslate2'
    tar.exe -xf $zip -C $out ctranslate2/ctranslate2.dll ctranslate2/libiomp5md.dll
    if ($LASTEXITCODE) {throw 'Cannot extract runtime libraries.'}
}
foreach ($name in $dlls.Keys) {
    $src = Join-Path $dllDir $name
    $dest = Join-Path $out $name
    Confirm-Ct2Asset $src $dlls[$name]
    if (-not (Test-Path -LiteralPath $dest)) {
        [IO.File]::Copy($src, $dest)
    }
    Confirm-Ct2Asset $dest $dlls[$name]
}

Push-Location -LiteralPath $out
try {
    # vcvars and compiler environment stay confined to the child shell.
    $setup = 'call "' + $vcvars + '" >nul && set "TEMP=%CD%" && set "TMP=%CD%" && '
    cmd.exe /d /c ($setup + 'dumpbin.exe /nologo /exports /out:exports.txt ctranslate2.dll')
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read CTranslate2 exports.' }
    $symbols = foreach ($line in [IO.File]::ReadLines((Join-Path $out 'exports.txt'))) {
        if ($line -match '^\s*\d+\s+[\dA-F]+\s+[\dA-F]+\s+(\?\S*ctranslate2@\S+)') {
            $Matches[1]
        }
    }
    if (-not ($symbols -like '?translate_batch@Translator@ctranslate2@@*')) {
        throw 'CTranslate2 translator symbols are missing.'
    }
    @('LIBRARY ctranslate2.dll','EXPORTS') + $symbols | Set-Content -LiteralPath 'ctranslate2.def' -Encoding ascii
    $makeLib = 'lib.exe /nologo /machine:x64 /def:ctranslate2.def /out:ctranslate2.lib'
    $compile = 'cl.exe /nologo /std:c++17 /utf-8 /EHsc /MD /O2 /DNDEBUG /ICTranslate2-4.8.1\include ..\..\..\scripts\ct2-bridge.cpp ctranslate2.lib /Fe:ct2-bridge.exe'
    cmd.exe /d /c ($setup + $makeLib + ' && ' + $compile)
    if ($LASTEXITCODE -ne 0) { throw 'Failed to build the CTranslate2 bridge.' }
    (Get-FileHash -LiteralPath (Join-Path $PSScriptRoot 'ct2-bridge.cpp') -Algorithm SHA256).Hash |
        Set-Content -LiteralPath 'source.sha256' -Encoding ascii
    Write-Output "Ready: $out\ct2-bridge.exe"
} finally {
    Pop-Location
}
