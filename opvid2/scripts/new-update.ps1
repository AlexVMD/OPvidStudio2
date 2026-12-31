#requires -Version 7.2
# Stage release assets. Never publish or put a signing key in a Git worktree.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Notes,
    [Parameter(Mandatory)][string]$Output,
    [string]$Components,
    [switch]$UnsignedWindows,
    [string]$KeyFile=(Join-Path $env:LOCALAPPDATA 'OPvid Publisher\studio2-ed25519.dpapi')
)
$ErrorActionPreference='Stop'
$root=(Resolve-Path "$PSScriptRoot/..").Path
if($env:OPVID2_UPDATE_KEY -or $env:OPVID2_UPDATE_URL){throw 'Remove development channel overrides.'}
$setup=(Resolve-Path -LiteralPath $Installer).Path
$notesPath=(Resolve-Path -LiteralPath $Notes).Path
$outputPath=[IO.Path]::GetFullPath($Output,$PWD.Path)
$key=(Resolve-Path -LiteralPath $KeyFile).Path
if($key.StartsWith((Split-Path $root -Parent)+'\',[StringComparison]::OrdinalIgnoreCase) -or [IO.Path]::GetExtension($key) -ne '.dpapi'){throw 'Use the protected publisher key outside the repository.'}
if(Test-Path -LiteralPath $outputPath){throw 'Release output must be new.'}
$spec=Get-Content -LiteralPath $notesPath -Raw|ConvertFrom-Json
$version=(Select-String -LiteralPath "$root/Cargo.toml" -Pattern '^version = "([^"]+)"'|Select-Object -First 1).Matches.Groups[1].Value
if($spec.version -cne $version -or (Split-Path $setup -Leaf) -cne "OPvid-Studio-$version-Setup.exe"){throw 'Version mismatch.'}
$sig=Get-AuthenticodeSignature -LiteralPath $setup
if($UnsignedWindows){
    if($sig.Status -ne 'NotSigned'){throw 'Expected an unsigned installer. Refusing to ignore an invalid signature.'}
    Write-Warning 'This installer has no Windows signature. The catalog must still be signed with Ed25519.'
} elseif($sig.Status -ne 'Valid' -or !$sig.TimeStamperCertificate){throw 'Supply a timestamped Windows signature or explicitly use -UnsignedWindows for an unsigned installer.'}
$hash=(Get-FileHash -LiteralPath $setup).Hash.ToLowerInvariant()
if((Get-Content -LiteralPath "$setup.sha256" -Raw).Trim() -cne "$hash  $(Split-Path $setup -Leaf)"){throw 'Installer checksum mismatch.'}
$extra=@()
if($Components){$extra+= (Resolve-Path -LiteralPath $Components).Path}
$target=if($env:CARGO_TARGET_DIR){[IO.Path]::GetFullPath($env:CARGO_TARGET_DIR,$PWD.Path)}else{Join-Path $root 'target/publisher'}
Push-Location $root
try {
    cargo build --offline --locked --release --target-dir $target --example update_feed --no-default-features
    if($LASTEXITCODE){throw 'Publisher build failed.'}
    $tool=Join-Path $target 'release/examples/update_feed.exe'
    $public=& $tool public $key
    if($LASTEXITCODE -or $public -cnotmatch '^[a-f0-9]{64}$' -or !(Select-String -SimpleMatch $public -Path src/updates/package.rs -Quiet)){throw 'Publisher key mismatch.'}
    & $tool release $key $notesPath $setup $outputPath @extra
    if($LASTEXITCODE){throw 'Release preparation failed.'}
    if((Get-FileHash -LiteralPath (Join-Path $outputPath (Split-Path $setup -Leaf))).Hash -ne $hash){throw 'Staged installer mismatch. Do not publish.'}
    Write-Output "Draft assets ready in $outputPath. Nothing uploaded."
} finally {Pop-Location}
