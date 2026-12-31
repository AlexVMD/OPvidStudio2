# Prepare Qwen Code for a developer build without changing global npm packages.
param([string]$Archive)
$ErrorActionPreference = 'Stop'
$base = Join-Path $PSScriptRoot '..\target'
$out = Join-Path $base 'debug\tools\qwen-0.34.0'
if (Get-Process opvid2 -ErrorAction SilentlyContinue) { throw 'Close OPvid 2 first.' }
if (Test-Path -LiteralPath $out) { throw "Qwen Code already present in $out" }
$node = (Get-Command node.exe -CommandType Application | Select-Object -First 1).Source
if ([int](& $node -p 'process.versions.node.split(".")[0]') -lt 22) { throw 'Node.js 22+ required.' }
if (-not $Archive) {
    $Archive = Join-Path $base 'qwen-code-0.34.0.tgz'
    Invoke-WebRequest 'https://registry.npmjs.org/@qwen-code/qwen-code/-/qwen-code-0.34.0.tgz' -OutFile $Archive
}
if ((Get-FileHash -LiteralPath $Archive -Algorithm SHA256).Hash -ne 'FC933BB3CCBCDC6FCB1A50FE7BA4ECA37D75F2E39A13E0AF0F0B6828E39F7D78') { throw 'Unexpected Qwen archive.' }
$staging = New-Item -ItemType Directory -Path (Join-Path $base "qwen-stage-$([guid]::NewGuid())")
tar.exe -xf $Archive -C $staging.FullName
if ($LASTEXITCODE -ne 0) { throw 'Cannot unpack Qwen Code.' }
$package = Join-Path $staging.FullName 'package'
$version = & $node (Join-Path $package 'cli.js') --version
if ($LASTEXITCODE -ne 0 -or $version -ne '0.34.0') { throw 'Unexpected CLI version.' }
New-Item -ItemType Directory -Force -Path (Split-Path $out) | Out-Null
Move-Item -LiteralPath $package -Destination $out
Write-Output "Qwen Code $version prepared in $out"
