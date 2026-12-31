#requires -Version 7.0
# Run on a fresh installation before first use. The installer is never executed here.
[CmdletBinding(DefaultParameterSetName='Directory')]
param(
    [Parameter(Mandatory)][string]$Stage,
    [Parameter(Mandatory,ParameterSetName='Directory')][string]$Installed,
    [Parameter(Mandatory,ParameterSetName='Snapshot')][string]$Snapshot,
    [switch]$NoMcp,
    [switch]$Cuda
)
$ErrorActionPreference='Stop'
$expected=@{}
foreach($line in Get-Content -LiteralPath "$Stage/SHA256SUMS.txt"){
    if($line -notmatch '^([a-f0-9]{64})  (.+)$'){throw 'Invalid release manifest'}
    $name=$Matches[2].Replace('/','\')
    $digest=$Matches[1]
    if(($NoMcp -and $name -eq 'opvid2-mcp.exe') -or (!$Cuda -and $name.StartsWith('speech\cuda\'))){continue}
    $expected.Add($name,$digest)
}
if($expected.Count -ne (54+[int][bool]$Cuda*31-[int][bool]$NoMcp)){throw 'Unexpected manifest size'}
$expected['LICENSE.txt']=(Get-FileHash "$PSScriptRoot/../../LICENSE").Hash
$expected['THIRD-PARTY.txt']=(Get-FileHash "$PSScriptRoot/../installer/THIRD-PARTY.txt").Hash
$expected['ffmpeg\LICENSE.txt']=(Get-FileHash "$PSScriptRoot/../installer/FFMPEG-LICENSE.txt").Hash
$temp=New-TemporaryFile
try {
    & "$PSScriptRoot/new-license-bundle.ps1" -Destination $temp.FullName
    $expected['THIRD-PARTY-LICENSES.txt']=(Get-FileHash -LiteralPath $temp.FullName).Hash
} finally {Remove-Item -LiteralPath $temp.FullName}
# Inno creates these two files on the target PC. Require their presence, check the signature separately.
$expected['unins000.exe']=$null
$expected['unins000.dat']=$null
$actual=@{}
if($PSCmdlet.ParameterSetName -eq 'Directory'){
    $base=(Resolve-Path -LiteralPath $Installed).Path
    foreach($file in Get-ChildItem -LiteralPath $base -File -Recurse -Force){
        $name=[IO.Path]::GetRelativePath($base,$file.FullName)
        if(!$expected.ContainsKey($name)){throw 'Unexpected file in installed directory.'}
        if(!$file.Length -or $file.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)){throw "Unexpected file type: $name"}
        $actual.Add($name,(Get-FileHash -LiteralPath $file.FullName).Hash)
    }
}else{
    # Import a listing produced in a disposable Windows environment, never execute it.
    foreach($line in Get-Content -LiteralPath $Snapshot){
        if($line -notmatch '^[^|]+\|([0-9a-f]{64})\|([^|]+)$'){throw 'Invalid snapshot'}
        $actual.Add($Matches[2],$Matches[1])
    }
}
if($actual.Count -ne $expected.Count){throw 'Unexpected file count in installation.'}
foreach($name in $expected.Keys){
    if(!$actual.ContainsKey($name) -or ($expected[$name] -and $actual[$name] -ne $expected[$name])){throw "Incorrect or missing file: $name"}
}
Write-Output "Verified $($expected.Count-2) file digests and both Inno Setup entries."
