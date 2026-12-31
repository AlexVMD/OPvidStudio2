#requires -Version 5.1
# Generate standalone snippets only. Never write to a client's home or change OPvid permissions.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Server,
    [string]$ProfileDirectory,
    [string]$OutputDirectory = (Join-Path $PSScriptRoot '../target/mcp-clients')
)
$ErrorActionPreference = 'Stop'
$exe = Get-Item -LiteralPath $Server
if ($exe.PSIsContainer -or $exe.Name -ne 'opvid2-mcp.exe') { throw 'Select opvid2-mcp.exe' }
$absolute = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
$out = [IO.Directory]::CreateDirectory($absolute).FullName
$entry = [ordered]@{ command = $exe.FullName; args = @() }
$lines = @('[mcp_servers.opvid]', ('command = ' + (ConvertTo-Json $exe.FullName -Compress)),
    'args = []', 'startup_timeout_sec = 20', 'tool_timeout_sec = 120')
if ($ProfileDirectory) {
    $dir = Get-Item -LiteralPath $ProfileDirectory
    if (!$dir.PSIsContainer) { throw 'The profile must be a directory.' }
    $entry.env = @{ OPVID2_PROFILE_DIR = $dir.FullName }
    $lines += @('', '[mcp_servers.opvid.env]', ('OPVID2_PROFILE_DIR = ' + (ConvertTo-Json $dir.FullName -Compress)))
}
# MCPorter parses string commands as shell-like arguments. An array
# preserves Windows backslashes and spaces in the executable name.
$porter = @{command = @($exe.FullName)}
if ($ProfileDirectory) { $porter.env = $entry.env }
$configs = [ordered]@{
    'opvid.codex.toml' = ($lines -join [Environment]::NewLine)
    'opvid.mcporter.json' = (ConvertTo-Json -Depth 6 -InputObject @{ mcpServers = @{ opvid = $porter }; imports = @() })
    'opvid.inspector.json' = (ConvertTo-Json -Depth 6 -InputObject @{ mcpServers = @{ opvid = $entry } })
}
foreach ($file in $configs.Keys) {
    $path = Join-Path $out $file
    if (Test-Path -LiteralPath $path) {throw "Already exists: $path. Choose a new -OutputDirectory."}
}
foreach ($file in $configs.Keys) {
    $path = Join-Path $out $file
    $stream = [IO.File]::Open($path, [IO.FileMode]::CreateNew)
    try {
        $bytes = [Text.Encoding]::UTF8.GetBytes($configs[$file] + [Environment]::NewLine)
        $stream.Write($bytes,0,$bytes.Length)
    } finally { $stream.Dispose() }
    Write-Output $path
}
