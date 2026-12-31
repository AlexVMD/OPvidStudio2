#requires -Version 7.0
# Собирает лёгкий установщик: внутри сама программа, остальное он скачивает при установке.
# Программу не пересобирает, а берёт из готовой проверенной папки.
[CmdletBinding()]
param(
    [ValidatePattern('^[0-9]+\.[0-9]+\.[0-9]+$')][string]$Version='2.0.10',
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][string]$Output,
    [switch]$Public,
    [ValidatePattern('^[0-9a-fA-F]{40}$')][string]$CertificateThumbprint,
    [string]$SignTool,
    [string]$Compiler='C:\Program Files (x86)\Inno Setup 6\ISCC.exe'
)
$ErrorActionPreference='Stop'
$Source=(Resolve-Path -LiteralPath $Source).Path
$setup=Join-Path $Output "OPvid-Studio-$Version-Setup.exe"
if (Test-Path -LiteralPath $setup) {throw "Installer already exists and is never overwritten: $setup"}

# Every file must match the list made when the application was checked.
$known=@{}
foreach ($line in Get-Content -LiteralPath "$Source\SHA256SUMS.txt") {
    if ($line -notmatch '^([0-9a-fA-F]{64})\s+\*?(.+)$') {continue}
    $known[$Matches[2].Replace('/','\')]=$Matches[1]
}
if($Version -ne ((Select-String -Path "$PSScriptRoot/../Cargo.toml" -Pattern '^version = "([^"]+)"'|Select-Object -First 1).Matches.Groups[1].Value)){throw 'Installer version differs from Cargo.toml'}
$approved=@{}
foreach($entry in Get-Content "$PSScriptRoot/../installer/runtime.sha256"){
    $rel=$entry.Substring(66).Replace('/','\')
    $approved[$rel]=$entry.Substring(0,64)
    if($known[$rel] -ne $approved[$rel]){throw "Unexpected component or hash: $rel"}
}
if($known.Count -ne $approved.Count+2 -or !$known['opvid2.exe'] -or !$known['opvid2-mcp.exe']){throw 'Use stage-release.ps1 to prepare the installer inputs.'}
$signArgs=@()
if($Public){
    $changes=git -C "$PSScriptRoot/.." status --porcelain -- .
    if($LASTEXITCODE -or $changes){throw 'Commit all OPvid 2 changes before a public build.'}
    if($env:OPVID2_UPDATE_KEY -or $env:OPVID2_UPDATE_URL){throw 'A public build must use the stable channel.'}
}
if($CertificateThumbprint -or $SignTool){
    if(!$CertificateThumbprint -or !$SignTool -or !(Test-Path -LiteralPath $SignTool -PathType Leaf)){throw 'Specify both SignTool and certificate for optional Windows signing.'}
    $changes=git -C "$PSScriptRoot/.." status --porcelain -- .
    if($LASTEXITCODE -or $changes){throw 'Commit all OPvid 2 changes before a public build.'}
    foreach($exe in 'opvid2.exe','opvid2-mcp.exe'){
        $signature=Get-AuthenticodeSignature -LiteralPath "$Source\$exe"
        if($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $CertificateThumbprint -or !$signature.TimeStamperCertificate){throw "Invalid or missing signature or timestamp: $exe"}
    }
    $signArgs=@('/DPublicBuild=1',('/Sopvid=$q'+(Resolve-Path -LiteralPath $SignTool).Path+'$q sign /sha1 '+$CertificateThumbprint+' /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 $f'))
} else {
    Write-Warning 'No Authenticode signature. Disclose this in the release notes and publish the verified checksum.'
}
# Files packed into the installer.
$taken=@(Get-ChildItem -Path "$Source\opvid2.exe","$Source\opvid2-mcp.exe","$Source\*.dll","$Source\TinyASR-*.txt","$Source\speech\cpu\vcomp140.dll","$Source\tools\argos\ct2-bridge.exe" -File)
if($taken.Count -ne 13){throw 'Unexpected installer file count'}
foreach ($file in $taken) {
    $name=$file.FullName.Substring($Source.Length+1)
    if (!$known.ContainsKey($name)) {throw "Not in SHA256SUMS.txt: $name"}
    if ((Get-FileHash -LiteralPath $file.FullName).Hash -ne $known[$name]) {throw "SHA-256 differs: $name"}
}
Write-Output "$($taken.Count) files match SHA256SUMS.txt"

# Files that Setup downloads. On an update it skips the ones already in place.
$packs=[ordered]@{yt='download\yt-dlp.exe';deno='download\deno.exe';ffmpeg='ffmpeg\*.exe';cpu='speech\cpu\*';cuda='speech\cuda\*'}
$runtime=@(Get-ChildItem -Path "$Source\*.dll" -File | ForEach-Object Name)+'vcomp140.dll'
$lines=foreach ($pack in $packs.Keys) {
    foreach ($name in $known.Keys | Where-Object {$_ -like $packs[$pack] -and (Split-Path $_ -Leaf) -notin $runtime} | Sort-Object) {"$pack|$($known[$name].ToLower())|$name"}
}
if($lines.Count -ne 43){throw 'Unexpected number of downloadable components'}
# The same verified manifest bounds the update rollback set and the pre-commit check.
# Include packed destinations, including CRT copies, but never scan a user's app folder.
$downloads = @($lines | ForEach-Object { $_.Split('|')[2] })
foreach ($name in $known.Keys | Sort-Object) {
    if ($name -in $downloads) {continue}
    $group = if ($name -eq 'opvid2-mcp.exe') {'mcp'} elseif ($name -like 'speech\cuda\*') {'gpu'} else {'main'}
    $lines += "$group|$($known[$name].ToLower())|$name"
}
if($lines.Count -ne $known.Count){throw 'Incomplete update rollback inventory'}
$list=New-TemporaryFile
$notices=New-TemporaryFile
try {
    Set-Content -LiteralPath $list -Value $lines -Encoding ascii
    & "$PSScriptRoot/new-license-bundle.ps1" -Destination $notices.FullName
    $null=New-Item -ItemType Directory -Force -Path $Output
    & $Compiler /Qp @signArgs "/DVersion=$Version" "/DSource=$Source" "/DList=$list" "/DNotices=$notices" "/O$Output" "$PSScriptRoot\..\installer\opvid2.iss"
    if ($LASTEXITCODE) {throw 'Inno Setup failed.'}
    if ($signArgs.Count) {
        $sig=Get-AuthenticodeSignature -LiteralPath $setup
        if($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Thumbprint -ne $CertificateThumbprint -or !$sig.TimeStamperCertificate){throw 'Setup signature verification failed.'}
    }
} finally {
    Remove-Item -LiteralPath $list,$notices
}
$hash=(Get-FileHash -LiteralPath $setup).Hash.ToLower()
Set-Content -LiteralPath "$setup.sha256" -Value "$hash  $(Split-Path $setup -Leaf)"
Get-Item -LiteralPath $setup | Select-Object Name,Length
$hash
