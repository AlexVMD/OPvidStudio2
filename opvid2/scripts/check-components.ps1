#requires -Version 7.2
# Read-only release audit. Run from any working directory.
[CmdletBinding()]
param(
    [switch]$Online,
    [switch]$VerifyMissingHashes,
    [switch]$ShowDigests,
    [switch]$FailOnChange,
    [string]$ReleaseRoot
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
function Read-Source([string]$Name) {
    Get-Content -LiteralPath (Join-Path $root $Name) -Raw
}
function Get-TextDigest([string]$Text) {
    $data = [Text.Encoding]::UTF8.GetBytes($Text.Replace("`r`n","`n").TrimEnd())
    [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($data)).ToLowerInvariant()
}
function Assert-Pin($Actual,$Expected,[string]$Context) {
    if ([string]$Actual -cne [string]$Expected) {
        throw "$Context expected '$Expected', found '$Actual'"
    }
}
function Assert-InSource([string]$Source,[string]$Text) {
    if (!$Text -or !(Read-Source $Source).Contains($Text,[StringComparison]::OrdinalIgnoreCase)) {
        throw "Missing pin in $Source - $Text"
    }
}

$manifest = Read-Source 'installer/components.json' | ConvertFrom-Json -AsHashtable
Assert-Pin $manifest.schema 1 'Manifest schema'
Assert-Pin $manifest.platform 'windows-x86_64' 'Target'
$runtime = Read-Source 'installer/runtime.sha256'
$engine = Read-Source src/models/engines.rs
$catalog = (Read-Source src/models/catalog.rs) -replace '(?s)const NLLB:.*?;\s*const E4B:', 'const E4B:'
$vendor = Join-Path $root 'vendor/tinyasr'
$source = (Get-ChildItem (Join-Path $vendor src) -File -Recurse | ForEach-Object {
    $name = [IO.Path]::GetRelativePath($vendor,$_.FullName).Replace('\','/')
    "$name $(Get-TextDigest (Get-Content -LiteralPath $_.FullName -Raw))"
} | Sort-Object) -join '|'
$lock = Read-Source Cargo.lock
$crates = [regex]::Matches($lock,'(?m)^name = "([^"]+)"\s+version = "([^"]+)"\s+source = "([^"]+)"\s+checksum = "([0-9a-f]{64})"')
$rows = $crates | ForEach-Object { "$($_.Groups[1].Value) $($_.Groups[2].Value) $($_.Groups[3].Value) $($_.Groups[4].Value)" }
$members = [regex]::Matches($engine + $catalog,'file\(\s*"([^"]+)",\s*([\d_]+),\s*"([0-9a-f]{64})"') |
    ForEach-Object { "$($_.Groups[1].Value) $($_.Groups[2].Value.Replace('_','')) $($_.Groups[3].Value)" }
if ($ShowDigests) {
    Write-Output "runtimeListSha256 $(Get-TextDigest $runtime)"
    Write-Output "fileSpecsSha256   $(Get-TextDigest ($members -join '|'))"
    Write-Output "sourceTreeSha256  $(Get-TextDigest $source)"
    Write-Output "packagesSha256    $(Get-TextDigest ($rows -join '|')) ($($rows.Count) packages)"
}
Assert-Pin $rows.Count ([regex]::Matches($lock,'(?m)^source = ').Count) 'Cargo.lock checksums'
Assert-Pin $rows.Count $manifest.cargo.publishedPackages 'Cargo package count'
Assert-Pin (Get-TextDigest ($rows -join '|')) $manifest.cargo.packagesSha256 'Cargo.lock sources'
Assert-Pin (Get-TextDigest ($members -join '|')) $manifest.fileSpecsSha256 'Rust file names, sizes and SHA-256'
Assert-Pin (Get-TextDigest $runtime) $manifest.runtimeListSha256 'installer/runtime.sha256'
$files = @{}
foreach ($line in $runtime.TrimEnd() -split '\r?\n') {
    if ($line -cnotmatch '^([a-f0-9]{64})  ([\w.-]+(?:/[\w.-]+)*)$' -or $line.Contains('..')) {
        throw "Invalid runtime pin $line"
    }
    $path = $Matches[2]
    $files.Add($path,$Matches[1])
}
if ($ReleaseRoot) {
    # Stage contains only the installer inputs. The complete inventory also
    # records components that Setup will fetch and CRT destination copies.
    $stage = (Resolve-Path -LiteralPath $ReleaseRoot).Path
    $checks = @{}
    foreach ($line in Get-Content -LiteralPath (Join-Path $stage SHA256SUMS.txt)) {
        if ($line -notmatch '^([a-f0-9]{64})  ([\w./-]+)$') { throw 'Invalid SHA256SUMS.txt entry' }
        $checks.Add($Matches[2],$Matches[1].ToLowerInvariant())
    }
    Assert-Pin $checks.Count ($files.Count + 2) 'Stage inventory count'
    foreach ($path in $files.Keys) { Assert-Pin $checks[$path] $files[$path] $path }
    $packed = @('opvid2.exe','opvid2-mcp.exe') + @($files.Keys | Where-Object {
        $_ -match '^([^/]+\.dll|TinyASR-[^/]+\.txt|speech/cpu/vcomp140\.dll|tools/argos/ct2-bridge\.exe)$'
    })
    $entries = Get-ChildItem -LiteralPath $stage -Recurse -Force
    if ($entries | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint }) { throw 'Redirected stage path' }
    Assert-Pin @($entries | Where-Object { !$_.PSIsContainer }).Count ($packed.Count + 1) 'Stage file count'
    foreach ($path in $packed) {
        $file = Join-Path $stage $path
        Assert-Pin (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant() $checks[$path] $path
        if ($path -eq 'msvcp140.dll') {
            Assert-Pin (Get-Item -LiteralPath $file).VersionInfo.FileVersion $manifest.visualCpp.version $path
        }
    }
    Write-Output "OK: $($packed.Count) staged binaries and notices match SHA256SUMS.txt"
}
foreach ($path in 'download/yt-dlp.exe','download/deno.exe') {
    Assert-InSource src/updates/package.rs $files[$path]
}
foreach ($path in $files.Keys) {
    $leaf = Split-Path $path -Leaf
    if ($path.Contains('/') -and $files.ContainsKey($leaf)) {
        Assert-Pin $files[$path] $files[$leaf] $path
    }
}
$setup = Read-Source installer/opvid2.iss
$package = Read-Source src/updates/package.rs
$ids = [regex]::Matches([regex]::Match($package,'(?s)const IDS:.*?= \[(.*?)\];').Groups[1].Value,'"([^"]+)"')
$base = [regex]::Matches([regex]::Match($package,'(?s)const BASE:.*?= \[(.*?)\];').Groups[1].Value,'"([^"]+)"')
$versions = @{}
for ($i=1;$i -lt $ids.Count;$i++) {
    $versions.Add($ids[$i].Groups[1].Value,$base[$i].Groups[1].Value)
}
$seen = @{}
foreach ($a in $manifest.downloads + $manifest.models) {
    if ($a.sha256 -cnotmatch '^[a-f0-9]{64}$' -or $a.size -le 0) { throw "Bad pin $($a.url)" }
    $seen.Add($a.url,$a)
}
function Test-SourcePin($Match,[string]$Kind) {
    $url = $Match.Groups[1].Value
    $a = $seen[$url]
    if (!$a) { throw "Undeclared $Kind download $url" }
    if ($Kind -eq 'setup') {
        Assert-Pin $Match.Groups[5].Value $a.id "$url component"
        Assert-Pin $Match.Groups[4].Value $a.delivery "$url group"
        Assert-Pin $Match.Groups[2].Value $a.sha256 "$url sha256"
        $size = $Match.Groups[3].Value
    } else {
        Assert-Pin $Match.Groups[3].Value $a.sha256 "$url sha256"
        $size = $Match.Groups[2].Value
    }
    Assert-Pin $size.Replace('_','') $a.size "$url bytes"
    $seen.Remove($url)
}
foreach ($m in [regex]::Matches($setup,'(?m)^Source: "(https://[^"]+)".*?Hash: "([0-9a-f]{64})"; ExternalSize: (\d+); Components: (\w+); Check: Fetched\(''(\w+)''\)')) {
    Test-SourcePin $m setup
}
foreach ($m in [regex]::Matches($engine,'url: "(https://[^"]+)",\s*file: file\(\s*[^,]+,\s*([\d_]+),\s*"([a-f0-9]{64})"')) {
    Test-SourcePin $m engine
}
foreach ($a in $manifest.downloads) {
    Assert-Pin $versions[$a.id] $a.version "$($a.id) Rust BASE"
    switch ($a.id) {
        { $_ -in 'yt','deno' } {
            Assert-InSource scripts/setup-download.ps1 $a.version
            Assert-InSource scripts/setup-download.ps1 $a.sha256
            Assert-InSource src/updates/package.rs $a.url
        }
        { $_ -in 'cpu','cuda' } {
            Assert-InSource scripts/setup-speech.ps1 ($a.url -replace '[^/]+$','')
            Assert-InSource scripts/setup-speech.ps1 "'$($a.id)' '$(Split-Path $a.url -Leaf)' '$($a.sha256)'"
        }
        'llama' { Assert-InSource scripts/prepare-llama.ps1 "'$(Split-Path $a.url -Leaf)' = '$($a.sha256)'" }
        'ct2' { Assert-InSource scripts/build-ct2-bridge.ps1 "v$($a.version)" }
    }
}
# Expand the two Rust model macros. Research-only NLLB is not in public builds.
foreach ($macro in 'tiny_file','whisper') {
    $body = [regex]::Match($catalog,"(?s)macro_rules! $macro .*?concat!\(\x22([^\x22]+)\x22").Groups[1].Value
    if (!$body) { throw "Unknown model macro $macro" }
    $suffix = if ($macro -eq 'whisper') {'.bin'} else {''}
    $catalog = [regex]::Replace($catalog,"$macro!\(\s*\x22([^\x22]+)\x22,", ('single("' + $body + '$1' + $suffix + '",'))
}
foreach ($m in [regex]::Matches($catalog,'(?:single\(|url:)\s*"(https://[^"]+)",\s*(?:file: )?(?:file\(\s*"[^"]+",\s*)?([\d_]+),\s*"([a-f0-9]{64})"')) {
    Test-SourcePin $m model
    if ($m.Groups[1].Value -match '/whisper') { Assert-InSource scripts/setup-speech.ps1 $m.Groups[3].Value }
}
if ($seen.Count) { throw "Pins without matching source: $($seen.Keys -join ', ')" }
foreach ($file in $manifest.bridge.url,$manifest.bridge.sha256) { Assert-InSource scripts/build-ct2-bridge.ps1 $file }
$qwen = $manifest.cli.qwen
foreach ($file in $qwen.url,$qwen.sha256) { Assert-InSource scripts/setup-qwen.ps1 $file }
Assert-InSource src/qwen.rs "tools/qwen-$($qwen.version)"
Assert-InSource scripts/setup-qwen.ps1 "-lt $($manifest.cli.node.minimum)"
Assert-InSource src/codex.rs 'codex.exe'
$tiny = $manifest.tinyasr
Assert-InSource vendor/tinyasr/NOTICE.txt "$($tiny.url)/tree/$($tiny.revision)"
Assert-InSource vendor/tinyasr/Cargo.toml ('version = "' + $tiny.version + '"')
Assert-Pin (Get-TextDigest $source) $tiny.sourceTreeSha256 'TinyASR source'
Write-Output "OK: $($manifest.downloads.Count) component downloads, $($manifest.models.Count) model files, $($files.Count) runtime pins, $($rows.Count) Cargo packages, TinyASR and CLI references."
if (!$Online -and !$VerifyMissingHashes) { return }

# Read public metadata only. Never execute the binaries being audited.
$script:changes = 0
$script:errors = 0
$cache = @{}
function Get-PublicJson([string]$Url) {
    if (!$cache.ContainsKey($Url)) {
        $cache[$Url] = Invoke-RestMethod -Uri $Url -TimeoutSec 25 -UserAgent 'OPvid-component-audit/1'
    }
    $cache[$Url]
}
function Show-Upstream([string]$Name, [string]$Pin, [string]$Latest) {
    if (!$Latest -or $Latest -notmatch '^[a-zA-Z0-9._+-]{1,100}$') { throw "Unexpected version for $Name" }
    if (!$Pin) { Write-Output "EXTERNAL $Name upstream $Latest" }
    elseif ($Pin -cne $Latest) {
        Write-Warning "REVIEW $Name pinned $Pin, upstream $Latest"
        $script:changes++
    } else { Write-Output "OK $Name $Pin" }
}
function Invoke-Audit([string]$Name, [scriptblock]$Action) {
    try { & $Action }
    catch {
        $script:errors++
        $message = ($_.Exception.Message -split '\r?\n')[0]
        Write-Warning "FAILED $Name - $message"
    }
}
function Test-OptionalDigest([string]$Url, [string]$Expected) {
    if ($Url -cnotmatch '^https://(github\.com|codeload\.github\.com|argos-net\.com|registry\.npmjs\.org|huggingface\.co)/') {
        throw 'Unexpected archive origin'
    }
    if (!$VerifyMissingHashes) {
        Write-Output "NO SHA-256 in metadata: $Url"
        return
    }
    # Use bounded streaming for assets lacking public SHA-256 metadata.
    $client = [Net.Http.HttpClient]::new()
    $client.Timeout = [TimeSpan]::FromMinutes(3)
    $cancel = [Threading.CancellationTokenSource]::new([TimeSpan]::FromMinutes(5))
    $hash = [Security.Cryptography.IncrementalHash]::CreateHash([Security.Cryptography.HashAlgorithmName]::SHA256)
    try {
        $response = $client.GetAsync($Url,[Net.Http.HttpCompletionOption]::ResponseHeadersRead,$cancel.Token).GetAwaiter().GetResult()
        $null = $response.EnsureSuccessStatusCode()
        if ($response.RequestMessage.RequestUri.Scheme -ne 'https') { throw 'Expected HTTPS' }
        $stream = $response.Content.ReadAsStream()
        $buffer = [byte[]]::new(65536)
        $bytes = 0L
        while (($n = $stream.ReadAsync($buffer,0,$buffer.Length,$cancel.Token).GetAwaiter().GetResult()) -gt 0) {
            $bytes += $n
            if ($bytes -gt 512MB) { throw 'Verification limit exceeded (512 MiB per asset)' }
            $hash.AppendData($buffer,0,$n)
        }
        Assert-Pin ([Convert]::ToHexString($hash.GetHashAndReset()).ToLowerInvariant()) $Expected $Url
        Write-Output "SHA-256 OK $Url"
    } finally {
        if ($response) { $response.Dispose() }
        $client.Dispose()
        $cancel.Dispose()
        $hash.Dispose()
    }
}
$checked = @{}
foreach ($a in $manifest.downloads) {
    Invoke-Audit $a.id {
        if ($a.id -eq 'ct2') {
            $wheel = Get-PublicJson "https://pypi.org/pypi/ctranslate2/$($a.version)/json"
            $asset = $wheel.urls | Where-Object url -CEQ $a.url | Select-Object -First 1
            Assert-Pin $asset.size $a.size $a.url
            Assert-Pin $asset.digests.sha256 $a.sha256 $a.url
            Show-Upstream 'CTranslate2' $a.version (Get-PublicJson 'https://pypi.org/pypi/ctranslate2/json').info.version
            Test-OptionalDigest $manifest.bridge.url $manifest.bridge.sha256
            return
        }
        if ($a.url -cnotmatch '^https://github\.com/([\w.-]+/[\w.-]+)/releases/download/([\w.-]+)/([\w.-]+)$') {
            throw "Unexpected release URL $($a.url)"
        }
        $repo = $Matches[1]
        $tag = $Matches[2]
        $name = $Matches[3]
        $release = Get-PublicJson "https://api.github.com/repos/$repo/releases/tags/$tag"
        $asset = $release.assets | Where-Object name -CEQ $name | Select-Object -First 1
        Assert-Pin $asset.size $a.size "$repo $name"
        if ($asset.digest -like 'sha256:*') { Assert-Pin $asset.digest "sha256:$($a.sha256)" "$repo $name" }
        else { Test-OptionalDigest $a.url $a.sha256 }
        if (!$checked.ContainsKey($repo)) {
            $latest = Get-PublicJson "https://api.github.com/repos/$repo/releases/latest"
            if ($tag -cmatch '^b\d+$') {
                # GitHub /latest excludes prereleases. Track the build series too.
                $build = Get-PublicJson "https://api.github.com/repos/$repo/releases?per_page=50" |
                    Where-Object { $_.tag_name -cmatch '^b\d+$' } |
                    Sort-Object { [long]$_.tag_name.Substring(1) } -Descending | Select-Object -First 1
                Show-Upstream "$repo build" $tag $build.tag_name
                if ($latest.published_at -gt $release.published_at -and $latest.tag_name -notlike 'b*') {
                    Show-Upstream "$repo stable" $tag $latest.tag_name
                }
            } else { Show-Upstream $repo $tag $latest.tag_name }
            $checked[$repo] = $true
        }
    }
}
Invoke-Audit TinyASR {
    $tip = Get-PublicJson 'https://api.github.com/repos/dkaraush/tinyasr/commits?per_page=1'
    Show-Upstream TinyASR $tiny.revision $tip[0].sha
}
foreach ($m in $manifest.models) {
    Invoke-Audit $m.url {
        if ($m.url -cmatch '^https://huggingface\.co/([\w.-]+/[\w.-]+)/resolve/([0-9a-f]{40})/([\w./-]+)$') {
            $repo = $Matches[1]
            $rev = $Matches[2]
            $filename = $Matches[3]
            $hf = "https://huggingface.co/api/models/$repo"
            $source = Get-PublicJson "$hf/revision/${rev}?blobs=true"
            $asset = $source.siblings | Where-Object rfilename -CEQ $filename | Select-Object -First 1
            Assert-Pin $asset.size $m.size "$repo $filename"
            if ($asset.lfs.sha256) { Assert-Pin $asset.lfs.sha256 $m.sha256 $m.url }
            else { Test-OptionalDigest $m.url $m.sha256 }
            if (!$checked.ContainsKey($repo)) {
                Show-Upstream $repo $rev (Get-PublicJson $hf).sha
                $checked[$repo] = $true
            }
        } elseif ($m.url -cmatch '^https://argos-net\.com/v1/(translate-\w\w_\w\w)-(\d+)_(\d+)\.argosmodel$') {
            $code = $Matches[1]
            $ver = "$($Matches[2]).$($Matches[3])"
            $index = Get-PublicJson 'https://raw.githubusercontent.com/argosopentech/argospm-index/main/index.json'
            $entry = $index | Where-Object code -CEQ $code | Sort-Object {[version]$_.package_version} -Descending | Select-Object -First 1
            Show-Upstream "Argos $code" $ver $entry.package_version
            Assert-Pin (Invoke-WebRequest -Uri $m.url -Method Head -TimeoutSec 25).Headers['Content-Length'][0] $m.size $m.url
            Test-OptionalDigest $m.url $m.sha256
        } else { throw 'Unknown model source' }
    }
}
Invoke-Audit Qwen {
    $pinned = Get-PublicJson "https://registry.npmjs.org/@qwen-code%2fqwen-code/$($qwen.version)"
    Assert-Pin $pinned.dist.tarball $qwen.url 'Qwen archive'
    Show-Upstream Qwen $qwen.version (Get-PublicJson 'https://registry.npmjs.org/@qwen-code%2fqwen-code/latest').version
    Test-OptionalDigest $qwen.url $qwen.sha256
}
Invoke-Audit Node {
    $lts = Get-PublicJson 'https://nodejs.org/dist/index.json' | Where-Object lts | Select-Object -First 1
    Show-Upstream 'Node.js LTS' '' $lts.version
}
Invoke-Audit Codex {
    Show-Upstream Codex '' (Get-PublicJson 'https://api.github.com/repos/openai/codex/releases/latest').tag_name
}
Write-Output "Review: $script:changes, failed checks: $script:errors."
if ($script:errors -or ($FailOnChange -and $script:changes)) { throw 'Component audit requires attention.' }
