param(
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'dist'
$manifest = Get-Content (Join-Path $root 'Cargo.toml') -Raw
$version = [regex]::Match($manifest, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
if (!$version) {
    throw 'Could not determine the application version.'
}
$package = Join-Path $dist "AnimeThemes-Encoder-$version-windows-x64"

function Invoke-Checked {
    param([string]$Program, [string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Program exited with code $LASTEXITCODE"
    }
}

New-Item -ItemType Directory -Force $dist | Out-Null

Push-Location $root
try {
    if (!$SkipBuild) {
        Invoke-Checked 'cargo' @('build', '--release', '--locked')
    }

    New-Item -ItemType Directory -Force $package | Out-Null
    Copy-Item -LiteralPath 'target/release/animethemes-encoder.exe' -Destination $package -Force
    Copy-Item -LiteralPath 'LICENSE', 'README.md' -Destination $package -Force
    $zip = Join-Path $dist 'AnimeThemes-Encoder-windows-x64.zip'
    $folder = Split-Path -Leaf $package
    Invoke-Checked "$env:SystemRoot\System32\tar.exe" @('-a', '-cf', $zip, '-C', $dist, "$folder/animethemes-encoder.exe", "$folder/LICENSE", "$folder/README.md")
    Write-Host "Created $zip"
} finally {
    Pop-Location
}
