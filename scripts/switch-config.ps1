# Point the "notebooklm" MCP server of Claude Desktop at the Rust program. With -Rollback, point it at the Python server.
# Usage: powershell -File scripts\switch-config.ps1 [-Rollback]
# Close Claude Desktop completely before you run this script. The app writes its own config when it closes.
param([switch]$Rollback, [string]$ConfigPath = (Join-Path $env:APPDATA 'Claude\claude_desktop_config.json'))

$ErrorActionPreference = 'Stop'
$cfg = $ConfigPath
$rust = Join-Path $PSScriptRoot '..\target\release\notebooklm-rs.exe' | Resolve-Path | Select-Object -ExpandProperty Path
$python = Join-Path $env:USERPROFILE '.notebooklm-venv\Scripts\notebooklm-mcp.exe'

$desktop = Get-Process -Name claude -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -like '*WindowsApps*Claude*' }
if ($desktop -and -not $PSBoundParameters.ContainsKey('ConfigPath')) { throw 'Claude Desktop is running. Close it completely (tray icon too), then run this again.' }

$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
Copy-Item $cfg "$cfg.bak-$stamp"
$json = Get-Content $cfg -Raw | ConvertFrom-Json
$target = if ($Rollback) { $python } else { $rust }
$entry = [pscustomobject]@{ command = $target; args = @() }
if ($json.mcpServers.PSObject.Properties.Name -contains 'notebooklm') { $json.mcpServers.notebooklm = $entry }
else { $json.mcpServers | Add-Member -NotePropertyName notebooklm -NotePropertyValue $entry }
# Write the new config to a temporary file, check it, then replace the live file in one step.
$WarningPreference = 'Stop'   # A warning about cut-off depth must stop the script. Otherwise other servers could change without notice.
$text = $json | ConvertTo-Json -Depth 100
$null = $text | ConvertFrom-Json   # The text must parse again.
$tmp = "$cfg.new"
[IO.File]::WriteAllText($tmp, $text, (New-Object Text.UTF8Encoding $false))  # no BOM
[IO.File]::Replace($tmp, $cfg, [Management.Automation.Language.NullString]::Value)
"notebooklm -> $target (backup: $cfg.bak-$stamp)"
