# Usage: .\scripts\set-fred-key.ps1 1     (writes the key into .env.publisher1)
# The key is typed/pasted into a masked prompt; it is never echoed or logged.
param([Parameter(Mandatory = $true)][ValidateRange(1, 3)][int]$Publisher)

$root = Split-Path -Parent $PSScriptRoot
$file = Join-Path $root ".env.publisher$Publisher"
if (-not (Test-Path $file)) { throw "Missing $file" }

$secure = Read-Host "FRED API key for publisher $Publisher (input hidden)" -AsSecureString
$key = [System.Net.NetworkCredential]::new("", $secure).Password.Trim()
if ($key -notmatch '^[a-z0-9]{32}$') {
    throw "That does not look like a FRED key (expected 32 lowercase letters/digits). Nothing was written."
}

$lines = Get-Content $file | ForEach-Object { if ($_ -match '^FRED_API_KEY=') { "FRED_API_KEY=$key" } else { $_ } }
[System.IO.File]::WriteAllLines($file, $lines, (New-Object System.Text.UTF8Encoding($false)))
Write-Host "OK: key saved to .env.publisher$Publisher"
