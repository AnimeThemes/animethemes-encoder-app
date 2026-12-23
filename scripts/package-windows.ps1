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

# Each application version ships the exact FFmpeg build pinned in ffmpeg.json.
$pin = Get-Content -LiteralPath (Join-Path $root 'ffmpeg.json') -Raw | ConvertFrom-Json
$ffmpeg = & (Join-Path $PSScriptRoot 'fetch-ffmpeg.ps1')

Push-Location $root
try {
    if (!$SkipBuild) {
        Invoke-Checked 'cargo' @('build', '--release', '--locked')
    }

    $bin = Join-Path $package 'ffmpeg/bin'
    New-Item -ItemType Directory -Force $bin | Out-Null
    Copy-Item -LiteralPath 'target/release/animethemes-encoder.exe' -Destination $package -Force
    Copy-Item -LiteralPath 'LICENSE', 'README.md' -Destination $package -Force
    Copy-Item -LiteralPath (Join-Path $ffmpeg 'bin/ffmpeg.exe') -Destination $bin -Force
    Copy-Item -LiteralPath (Join-Path $ffmpeg 'bin/ffprobe.exe') -Destination $bin -Force
    Copy-Item -LiteralPath (Join-Path $ffmpeg 'LICENSE') -Destination (Join-Path $package 'ffmpeg') -Force
    Copy-Item -LiteralPath (Join-Path $ffmpeg 'README.txt') -Destination (Join-Path $package 'ffmpeg') -Force

    $version = @(& (Join-Path $bin 'ffmpeg.exe') -version)[0]
    if ($LASTEXITCODE -ne 0 -or !$version) {
        throw 'Bundled FFmpeg failed to start.'
    }
    if ($version -notlike "ffmpeg version $($pin.version)-*") {
        throw "Expected FFmpeg $($pin.version), but the package contains: $version"
    }

    @(
        $version
        "Archive: $($pin.url)"
        "SHA-256: $($pin.sha256)"
        'Build configuration, exact source revision, and license are included in ffmpeg/README.txt and ffmpeg/LICENSE.'
    ) | Set-Content -LiteralPath (Join-Path $package 'FFMPEG-BUILD.txt') -Encoding utf8

    $zip = Join-Path $dist 'AnimeThemes-Encoder-windows-x64.zip'
    Invoke-Checked "$env:SystemRoot\System32\tar.exe" @('-a', '-cf', $zip, '-C', $dist, (Split-Path -Leaf $package))
    Write-Host "Created $zip"
} finally {
    Pop-Location
}
