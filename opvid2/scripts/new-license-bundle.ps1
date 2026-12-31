#requires -Version 7.0
param([Parameter(Mandatory)][string]$Destination)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
$static="$root/installer/licenses"
$meta=cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc --manifest-path "$root/Cargo.toml"
if($LASTEXITCODE){throw 'Cannot enumerate dependencies'}
$packages=($meta | ConvertFrom-Json -AsHashtable -Depth 80).packages
$docs=[ordered]@{}
function Add-NoticeText([string]$Label,[string]$Path) {
    $item=Get-Item -LiteralPath $Path
    if ($item.LinkType -or $item.Length -gt 500000) {throw "Invalid license file for $Label"}
    $key=(Get-FileHash -LiteralPath $item.FullName).Hash
    if(!$docs.Contains($key)){
        $text=[IO.File]::ReadAllText($item.FullName)
        if($text.Contains([char]0) -or $text -match '(?i)[a-z]:[\\/]+users[\\/]|[a-z]:[\\/]+[^\s]+[\\/]+target[\\/]'){throw "Invalid text in $Label"}
        $docs[$key]=@{Body=$text.Trim();Labels=@()}
    }
    $docs[$key].Labels+=$Label
}
foreach($p in ($packages |Sort-Object name,version)){
    if($p.name -eq 'opvid2'){continue}
    $files=@(Get-ChildItem -LiteralPath (Split-Path $p.manifest_path) -File | Where-Object Name -Match '^(LICENSE|LICENCE|COPYRIGHT|COPYING|UNLICENSE|NOTICE)([._-]|$)'|Sort-Object Name)
    if(!$files.Count){
        $fallback=switch -Regex ($p.name){
            '^iced_' {'iced';break}
            '^lyon' {'lyon';break}
            '^hexf-parse$' {'CC0-1.0';break}
            '^zune-' {'zune';break}
            default {$p.name}
        }
        $files=@(Get-Item -LiteralPath "$static/$fallback.txt")
    }
    foreach($f in $files){Add-NoticeText "$($p.name) $($p.version) [$($p.license)] $($f.Name)" $f.FullName}
}
foreach($lib in 'CTranslate2','Deno','ggml','llama.cpp','SDL2','whisper.cpp','yt-dlp','LLVM-OpenMP'){
    Add-NoticeText $lib "$static/$lib.txt"
}
Add-NoticeText 'Fira Sans (optional font in vendored Iced sources)' "$root/vendor/iced_graphics/fonts/OFL.txt"
$lines=foreach($d in $docs.Values){
    '------------------------------------------------------------'
    $d.Labels
    ''
    $d.Body
    ''
}
[IO.File]::WriteAllLines($Destination,[string[]]$lines)
Write-Output "$($packages.Count-1) Cargo packages, $($docs.Count) distinct notice texts."
