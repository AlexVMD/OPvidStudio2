#requires -Version 7.0
# Assemble only the fixed installer inputs. Never copy a working profile or model.
param(
    [Parameter(Mandatory)][string]$Runtime,
    [Parameter(Mandatory)][string]$Binaries,
    [Parameter(Mandatory)][string]$Destination
)
$ErrorActionPreference='Stop'
if(Test-Path -LiteralPath $Destination){throw 'Choose a new, empty staging directory.'}
$stage=(New-Item -ItemType Directory -Path $Destination).FullName
$lines=Get-Content -LiteralPath "$PSScriptRoot/../installer/runtime.sha256"
foreach($line in $lines){
    if($line -notmatch '^([a-f0-9]{64})  ([a-z0-9._/-]+)$' -or $Matches[2].Contains('..')){throw 'Bad runtime manifest entry'}
    $path=$Matches[2]
    $expected=$Matches[1]
    if($path -notmatch '^([^/]+\.dll|TinyASR-[^/]+\.txt|speech/cpu/vcomp140\.dll|tools/argos/ct2-bridge\.exe)$'){continue}
    $src=Get-Item -LiteralPath (Join-Path $Runtime $path)
    if($src.LinkType -eq 'SymbolicLink' -or (Get-FileHash -LiteralPath $src.FullName).Hash -ne $expected){throw "Unverified runtime file: $path"}
    $dst=Join-Path $stage $path
    [void][IO.Directory]::CreateDirectory((Split-Path $dst))
    Copy-Item -LiteralPath $src.FullName -Destination $dst
}
foreach($file in 'opvid2.exe','opvid2-mcp.exe'){
    Copy-Item -LiteralPath (Join-Path $Binaries $file) -Destination $stage
    $hash=(Get-FileHash -LiteralPath (Join-Path $stage $file)).Hash.ToLowerInvariant()
    $lines+="$hash  $file"
}
Set-Content -LiteralPath "$stage/SHA256SUMS.txt" -Value $lines -Encoding ascii
