# Builds ClipStrap.exe (Rust, release) into .\dist
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw 'build failed' }
    New-Item -ItemType Directory -Force -Path (Join-Path $PSScriptRoot 'dist') | Out-Null
    Copy-Item (Join-Path $PSScriptRoot 'target\release\ClipStrap.exe') (Join-Path $PSScriptRoot 'dist\ClipStrap.exe') -Force
    $exe = Join-Path $PSScriptRoot 'dist\ClipStrap.exe'
    Write-Host ('built ' + $exe + ' (' + [math]::Round((Get-Item $exe).Length / 1MB, 1) + ' MB)')
}
finally {
    Pop-Location
}
