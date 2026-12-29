param([string]$Root, [string]$Package, [int]$AppPid)

$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path -LiteralPath $Root).ProviderPath
$Package = (Resolve-Path -LiteralPath $Package).ProviderPath
$stage = (Resolve-Path -LiteralPath $PSScriptRoot).ProviderPath
$parent = Split-Path -Parent $Root

if ((Split-Path -Parent $stage) -ne $parent -or
    (Split-Path -Leaf $stage) -notmatch '^\.animethemes-update-[a-zA-Z0-9]+$' -or
    (Split-Path -Parent $Package) -ne (Join-Path $stage 'unpacked')) {
    throw 'Invalid update staging directory.'
}

Wait-Process -Id $AppPid -ErrorAction SilentlyContinue

$backup = Join-Path $stage 'backup'
$files = @('animethemes-encoder.exe', 'README.md', 'LICENSE')
$modified = @()
$installRoot = $Root
$canClean = $true

try {
    New-Item -ItemType Directory -Path $backup | Out-Null
    foreach ($file in $files) {
        if (!(Test-Path -LiteralPath (Join-Path $Package $file) -PathType Leaf)) {
            throw "Missing $file"
        }
        $destination = Join-Path $Root $file
        if (Test-Path -LiteralPath $destination -PathType Leaf) {
            Copy-Item -LiteralPath $destination -Destination (Join-Path $backup $file) -Force
        }
    }

    foreach ($file in $files) {
        $modified += $file
        Copy-Item -LiteralPath (Join-Path $Package $file) -Destination (Join-Path $Root $file) -Force
    }

    $folder = Split-Path -Leaf $Root
    $stableFolder = 'AnimeThemes-Encoder'
    $stableRoot = Join-Path $parent $stableFolder
    if ($folder -match '^AnimeThemes-Encoder-\d+\.\d+\.\d+(?:[-+][\w.+-]+)?-windows-(x64|arm64)$' -and
        !(Test-Path -LiteralPath $stableRoot)) {
        try {
            Rename-Item -LiteralPath $Root -NewName $stableFolder
            $installRoot = $stableRoot
        } catch {
            Write-Warning "Could not rename the installation folder. $($_.Exception.Message)"
        }
    }

    Start-Process -FilePath (Join-Path $installRoot 'animethemes-encoder.exe') -WorkingDirectory $installRoot
} catch {
    $canClean = $false
    foreach ($file in $modified) {
        $previous = Join-Path $backup $file
        $destination = Join-Path $installRoot $file
        if (Test-Path -LiteralPath $previous -PathType Leaf) {
            Copy-Item -LiteralPath $previous -Destination $destination -Force
        } elseif (Test-Path -LiteralPath $destination -PathType Leaf) {
            Remove-Item -LiteralPath $destination -Force
        }
    }
    $canClean = $true
    Write-Warning "Could not install the update. $($_.Exception.Message)"
    Start-Process -FilePath (Join-Path $installRoot 'animethemes-encoder.exe') -WorkingDirectory $installRoot
} finally {
    if ($canClean) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
