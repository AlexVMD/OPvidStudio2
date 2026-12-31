#requires -Version 7.0
# Build both targets from locked sources, stage approved dependencies, then compile Inno Setup.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Runtime,
    [Parameter(Mandatory)][string]$Output,
    [switch]$Public,
    [ValidatePattern('^[0-9a-fA-F]{40}$')][string]$CertificateThumbprint,
    [string]$SignTool,
    [string]$Compiler='C:\Program Files (x86)\Inno Setup 6\ISCC.exe'
)
$ErrorActionPreference='Stop'
$root=(Resolve-Path "$PSScriptRoot/..").Path
$runtimePath=(Resolve-Path -LiteralPath $Runtime).Path
$outPath=[IO.Path]::GetFullPath($Output,$PWD.Path)
if (Test-Path -LiteralPath $outPath){throw 'Choose a new release directory.'}
# Installed copies use their own binaries. Only build inputs and outputs need to be idle.
$busy = Get-Process -Name opvid2,opvid2-mcp -ErrorAction SilentlyContinue | Where-Object {
    !$_.Path -or $_.Path.StartsWith("$root\",[StringComparison]::OrdinalIgnoreCase) -or
        $_.Path.StartsWith("$runtimePath\",[StringComparison]::OrdinalIgnoreCase)
}
if ($busy){throw 'Close OPvid processes running from the checkout or runtime directory first.'}
$sign=@{}
if($Public){
    if($env:OPVID2_UPDATE_KEY -or $env:OPVID2_UPDATE_URL){throw 'A public build must use the stable channel and public key in the reviewed sources.'}
    & "$PSScriptRoot/check-components.ps1" -Online -VerifyMissingHashes
    $sign=@{Public=$true}
}
if($CertificateThumbprint -or $SignTool){
    if(!$CertificateThumbprint -or !$SignTool){throw 'Supply both signing parameters.'}
    $tool=(Resolve-Path -LiteralPath $SignTool).Path
    $cert=Get-Item -LiteralPath "Cert:\CurrentUser\My\$CertificateThumbprint"
    if(!$cert.HasPrivateKey -or $cert.NotAfter -lt (Get-Date)){throw 'Certificate is unavailable or expired.'}
    $sign=@{Public=$Public;CertificateThumbprint=$CertificateThumbprint;SignTool=$tool}
}
if($Public){
    $changes=git -C $root status --porcelain -- .
    if($LASTEXITCODE -or $changes){throw 'Public builds require a clean OPvid 2 checkout.'}
}
$target=Join-Path $root ('target\release-'+[guid]::NewGuid())
$saved=@{}
foreach($var in 'CARGO_TARGET_DIR','CARGO_ENCODED_RUSTFLAGS','OPVID2_PROFILE_DIR','RUSTFLAGS'){
    $saved[$var]=[Environment]::GetEnvironmentVariable($var)
}
Push-Location $root
try {
    $env:CARGO_TARGET_DIR=$target
    $env:OPVID2_PROFILE_DIR="$target\qa-profile"
    $env:RUSTFLAGS=$null
    $env:CARGO_ENCODED_RUSTFLAGS=@("--remap-path-prefix=$HOME\.cargo\registry\src=crates","--remap-path-prefix=$root=opvid2","--remap-path-prefix=$HOME\.rustup=rustup") -join [char]0x1f
    $version=(Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"'|Select-Object -First 1).Matches.Groups[1].Value
    cargo fmt --check
    if($LASTEXITCODE){throw 'Formatting check failed'}
    foreach($exe in 'opvid2-mcp','opvid2'){
        $features=@()
        if($exe -eq 'opvid2-mcp'){$features+='--no-default-features'}
        cargo clippy --offline --locked --all-targets @features -- -D warnings
        if($LASTEXITCODE){throw 'Clippy failed'}
        cargo test --offline --locked @features
        if($LASTEXITCODE){throw 'Tests failed'}
        cargo build --offline --locked --release --bin $exe @features
        if($LASTEXITCODE){throw 'Release build failed'}
        if($CertificateThumbprint){
            & $tool sign /sha1 $CertificateThumbprint /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 "$target\release\$exe.exe"
            if($LASTEXITCODE){throw "Signing failed for $exe"}
        }
    }
    & "$PSScriptRoot/stage-release.ps1" -Runtime $runtimePath -Binaries "$target/release" -Destination "$target/stage"
    & "$PSScriptRoot/check-components.ps1" -ReleaseRoot "$target/stage"
    & "$PSScriptRoot/build-installer.ps1" -Version $version -Source "$target/stage" -Output $outPath -Compiler $Compiler @sign
} finally {
    Pop-Location
    foreach($var in $saved.Keys){[Environment]::SetEnvironmentVariable($var,$saved[$var])}
    Write-Output "Build workspace retained for verification: $target"
}
