# Builds ClipStrap.exe (self contained, single file) into .\dist
param([switch]$SkipPublish)

$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    if (-not $SkipPublish) {
        dotnet publish -c Release -o dist
        if ($LASTEXITCODE -ne 0) { throw 'publish failed' }
        $exe = Join-Path $PSScriptRoot 'dist\ClipStrap.exe'
        Write-Host ('built ' + $exe + ' (' + [math]::Round((Get-Item $exe).Length / 1MB, 1) + ' MB)')
    }
    else {
        dotnet build -c Release
        if ($LASTEXITCODE -ne 0) { throw 'build failed' }
    }
}
finally {
    Pop-Location
}
