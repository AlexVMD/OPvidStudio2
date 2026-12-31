#requires -Version 7.0
# Debug only. Offline by default. No access to model directories or OPvid 1.
param([switch]$Download)
$ErrorActionPreference = 'Stop'
$version = 'b13810'
$baseUrl = "https://github.com/ggml-org/llama.cpp/releases/download/$version"
$archives = [ordered]@{
    'cudart-llama-bin-win-cuda-12.4-x64.zip' = '8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6'
    'llama-b13810-bin-win-cuda-12.4-x64.zip' = 'a86ca76b4547d140fbd43d5410149126d15260302edc144d4f76548700269f32'
}

function Assert-LlamaIdle {
    if (Get-Process -Name opvid2,llama-server -ErrorAction SilentlyContinue) {
        throw 'Close OPvid 2 and llama-server before preparing the QA runtime.'
    }
}

function Get-LlamaDirectory([string]$Path) {
    if ($Path -notmatch '^[A-Za-z]:[\\/]') { throw 'A local absolute path is required.' }
    $full = [IO.Path]::GetFullPath($Path)
    $root = [IO.Path]::GetPathRoot($full)
    if ([IO.DriveInfo]::new($root).DriveType -ne [IO.DriveType]::Fixed) {
        throw 'A fixed local drive is required.'
    }
    $current = $root
    foreach ($part in $full.Substring($root.Length).Split('\', [StringSplitOptions]::RemoveEmptyEntries)) {
        $current = [IO.Path]::Combine($current, $part)
        if (-not [IO.Directory]::Exists($current)) {
            [IO.Directory]::CreateDirectory($current) | Out-Null
        }
        $attrs = [IO.File]::GetAttributes($current)
        if (($attrs -band [IO.FileAttributes]::ReparsePoint) -or -not ($attrs -band [IO.FileAttributes]::Directory)) {
            throw "Expected an ordinary local directory: $current"
        }
    }
    return $current
}

function Open-LlamaArchive([string]$Name, [string]$Hash) {
    $path = Join-Path $cache $Name
    if (-not [IO.File]::Exists($path)) {
        if (-not $Download) { throw "Missing $path. Use -Download to fetch this archive." }
        $stage = Join-Path $cache "$([guid]::NewGuid()).download"
        try {
            curl.exe -q --fail --silent --show-error --location --proto '=https' --retry 2 --connect-timeout 20 --max-time 1200 -o $stage "$baseUrl/$Name"
            if ($LASTEXITCODE -ne 0) { throw "Download failed: $Name" }
            if ((Get-FileHash -LiteralPath $stage -Algorithm SHA256).Hash -ne $Hash) {
                throw "Unexpected SHA-256: $Name"
            }
            [IO.File]::Move($stage, $path)
        } finally {
            if ([IO.File]::Exists($stage)) { Remove-Item -LiteralPath $stage }
        }
    }
    if ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) {
        throw "Refusing a redirected archive: $path"
    }
    # Keep the verified handle open through extraction.
    $stream = [IO.File]::OpenRead($path)
    try {
        if ((Get-FileHash -InputStream $stream -Algorithm SHA256).Hash -ne $Hash) {
            throw "Unexpected SHA-256: $Name"
        }
        $stream.Position = 0
        return [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Read, $false)
    } catch {
        $stream.Dispose()
        throw
    }
}

function Get-LlamaFileName([IO.Compression.ZipArchiveEntry]$Entry) {
    $parts = $Entry.FullName.Replace('\', '/').Split('/')
    $leaf = $parts[-1]
    if (($leaf -ne 'llama-server.exe' -and $leaf -notmatch '\.dll$') -or $Entry.FullName -match 'rpc') { return }
    # Only materialize the checked basename. Never extract paths from an archive.
    foreach ($part in $parts) {
        if ($part -notmatch '^[a-z0-9_][a-z0-9_+.-]*$' -or $part.EndsWith('.') -or
            $part -match '^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\.|$)') {
            throw "Unsafe archive path: $($Entry.FullName)"
        }
    }
    if ($Entry.Length -le 0 -or ($Entry.ExternalAttributes -band 0xF0000000L) -eq 0xA0000000L) {
        throw "Invalid archive member: $leaf"
    }
    return $leaf
}

function Install-LlamaEntry([string]$Name, [IO.Compression.ZipArchiveEntry]$Entry) {
    $path = Join-Path $runtime $Name
    $stream = $Entry.Open()
    try {
        if ([IO.File]::Exists($path)) {
            $expected = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash
            if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $expected) {
                throw "Existing file does not match the verified archive: $path"
            }
            return
        }
        $stage = Join-Path $runtime "$([guid]::NewGuid()).tmp"
        try {
            $dest = [IO.File]::Open($stage, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
            try {
                $stream.CopyTo($dest)
                if ($dest.Length -ne $Entry.Length) { throw "Incomplete extraction: $Name" }
            } finally {
                $dest.Dispose()
            }
            [IO.File]::Move($stage, $path)
        } finally {
            if ([IO.File]::Exists($stage)) { Remove-Item -LiteralPath $stage }
        }
    } finally {
        $stream.Dispose()
    }
}

Assert-LlamaIdle
$cache = Get-LlamaDirectory (Join-Path $PSScriptRoot '../target/qa12')
$opened = @()
$files = @{}
try {
    foreach ($name in $archives.Keys) {
        $zip = Open-LlamaArchive $name $archives[$name]
        $opened += $zip
        foreach ($entry in $zip.Entries) {
            $leaf = Get-LlamaFileName $entry
            if (-not $leaf) { continue }
            if ($files.ContainsKey($leaf)) { throw "Duplicate archive member: $leaf" }
            $files[$leaf] = $entry
        }
    }
    foreach ($name in 'llama-server.exe','llama.dll','ggml.dll','ggml-base.dll','ggml-cuda.dll','cudart64_12.dll') {
        if (-not $files.ContainsKey($name)) { throw "Missing runtime component: $name" }
    }
    Assert-LlamaIdle
    $runtime = Get-LlamaDirectory (Join-Path $PSScriptRoot "../target/debug/tools/gemma/$version")
    foreach ($item in Get-ChildItem -LiteralPath $runtime -Force) {
        if (-not $files.ContainsKey($item.Name) -or $item.PSIsContainer -or
            ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Unexpected runtime entry: $($item.Name)"
        }
    }
    foreach ($name in $files.Keys) {
        if ($name -ne 'llama-server.exe') { Install-LlamaEntry $name $files[$name] }
    }
    Install-LlamaEntry 'llama-server.exe' $files['llama-server.exe']
    Write-Output "llama.cpp $version QA runtime ready: $runtime"
} finally {
    foreach ($zip in $opened) { $zip.Dispose() }
}
