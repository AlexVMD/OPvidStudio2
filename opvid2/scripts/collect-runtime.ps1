#requires -Version 7.2
# Collect only files pinned by this checkout. Never scan a user's profile.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installed,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference='Stop'
$source=(Resolve-Path -LiteralPath $Installed).Path
$dest=[IO.Path]::GetFullPath($Output,$PWD.Path)
if(Test-Path -LiteralPath $dest){throw 'Choose a new output directory.'}
$manifest=Get-Content -LiteralPath "$PSScriptRoot/../installer/runtime.sha256"
$files=@{}
foreach($line in $manifest){
    if($line -cnotmatch '^([a-f0-9]{64})  ([a-zA-Z0-9._/-]+)$'){throw 'Unrecognized runtime manifest entry.'}
    $expected=$Matches[1]
    $rel=$Matches[2]
    if($rel -notmatch '^([\w.-]+\.dll|TinyASR-(LICENSE|NOTICE)\.txt|speech/cpu/vcomp140\.dll|tools/argos/ct2-bridge\.exe)$'){continue}
    $path=Join-Path $source $rel
    $item=Get-Item -LiteralPath $path
    if($item.LinkType -or $item.PSIsContainer -or (Get-FileHash -LiteralPath $path).Hash -ne $expected){throw "Unexpected file or hash for $rel"}
    $files[$rel]=$expected
}
if($files.Count -ne 11){throw 'Incomplete runtime.'}
$null=New-Item -Path $dest -ItemType Directory
foreach($rel in $files.Keys){
    $out=Join-Path $dest $rel
    $null=[IO.Directory]::CreateDirectory((Split-Path $out -Parent))
    [IO.File]::Copy((Join-Path $source $rel),$out,$false)
    if((Get-FileHash -LiteralPath $out).Hash -ne $files[$rel]){throw "Copy mismatch for $rel"}
}
Write-Output "Verified $($files.Count) runtime files."
