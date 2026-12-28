param(
    [string]$Root = '',
    [switch]$SileroVadOnly,
    [switch]$CheckOnly
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[System.Net.ServicePointManager]::SecurityProtocol = [System.Net.SecurityProtocolType]::Tls12

if (-not $Root) {
    $Root = Split-Path -Parent $PSScriptRoot
}
$Root = (Resolve-Path -LiteralPath $Root).Path
$releaseBase = 'https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models'

function Get-Sha256 {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        return $null
    }
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $stream = $null
    try {
        $stream = [System.IO.File]::OpenRead($Path)
        $hashBytes = $sha.ComputeHash($stream)
        return ([System.BitConverter]::ToString($hashBytes) -replace '-', '').ToLowerInvariant()
    } finally {
        if ($null -ne $stream) { $stream.Dispose() }
        $sha.Dispose()
    }
}

function Test-Asset {
    param([hashtable]$Spec)
    $path = Join-Path $Root $Spec.Relative
    $sha = Get-Sha256 $path
    return ($null -ne $sha) -and ($sha -eq $Spec.Sha256)
}

function Save-Download {
    param([string]$Url, [string]$Destination)
    $dir = Split-Path -Parent $Destination
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
    $tmp = $Destination + '.download'
    if (Test-Path -LiteralPath $tmp) {
        Remove-Item -LiteralPath $tmp -Force
    }
    Write-Host ('[models] downloading ' + $Url)
    try {
        Invoke-WebRequest -Uri $Url -OutFile $tmp -UseBasicParsing -TimeoutSec 900
        Move-Item -LiteralPath $tmp -Destination $Destination -Force
    } finally {
        if (Test-Path -LiteralPath $tmp) {
            Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
        }
    }
}

function Save-VerifiedDownload {
    param([string]$Url, [string]$Destination, [string]$ExpectedSha256)
    $dir = Split-Path -Parent $Destination
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
    $tmp = $Destination + '.download'
    if (Test-Path -LiteralPath $tmp) {
        Remove-Item -LiteralPath $tmp -Force
    }
    Write-Host ('[models] downloading ' + $Url)
    try {
        Invoke-WebRequest -Uri $Url -OutFile $tmp -UseBasicParsing -TimeoutSec 600
        $sha = Get-Sha256 $tmp
        if ($sha -ne $ExpectedSha256) {
            throw ('Downloaded file checksum mismatch: ' + $Url + ' expected ' + $ExpectedSha256 + ' got ' + $sha)
        }
        Move-Item -LiteralPath $tmp -Destination $Destination -Force
    } finally {
        if (Test-Path -LiteralPath $tmp) {
            Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
        }
    }
}

function Ensure-FromArchive {
    param(
        [array]$Specs,
        [string]$ArchiveUrl,
        [string]$ArchiveName
    )
    $missing = @($Specs | Where-Object { -not (Test-Asset $_) })
    if ($missing.Count -eq 0) {
        return
    }
    foreach ($spec in $missing) {
        Write-Host ('[models] missing ' + $spec.Relative + ', fetching ' + $ArchiveName)
    }

    $cacheDir = Join-Path $Root 'rust\target\model-cache'
    New-Item -ItemType Directory -Path $cacheDir -Force | Out-Null
    $archivePath = Join-Path $cacheDir $ArchiveName
    if (-not (Test-Path -LiteralPath $archivePath) -or ((Get-Item -LiteralPath $archivePath).Length -eq 0)) {
        Save-Download -Url $ArchiveUrl -Destination $archivePath
    }

    $extractDir = Join-Path $cacheDir ($ArchiveName + '.extracted')
    if (Test-Path -LiteralPath $extractDir) {
        Remove-Item -LiteralPath $extractDir -Recurse -Force
    }
    New-Item -ItemType Directory -Path $extractDir -Force | Out-Null

    $tar = Join-Path $env:SystemRoot 'System32\tar.exe'
    if (-not (Test-Path -LiteralPath $tar)) {
        $tar = 'tar.exe'
    }
    & $tar -xf $archivePath -C $extractDir
    if ($LASTEXITCODE -ne 0) {
        throw ('Failed to extract model archive: ' + $archivePath)
    }

    $candidates = @(Get-ChildItem -LiteralPath $extractDir -Recurse -File -ErrorAction SilentlyContinue |
        Where-Object { $_.Extension -eq '.onnx' -or $_.Name -eq 'tokens.txt' })
    $hashed = @{}
    foreach ($candidate in $candidates) {
        $hashed[(Get-Sha256 $candidate.FullName)] = $candidate.FullName
    }
    foreach ($spec in $missing) {
        if (-not $hashed.ContainsKey($spec.Sha256)) {
            throw ('Model file not found in archive ' + $ArchiveName + ': ' + $spec.Relative)
        }
        $source = $hashed[$spec.Sha256]
        $destination = Join-Path $Root $spec.Relative
        $destDir = Split-Path -Parent $destination
        New-Item -ItemType Directory -Path $destDir -Force | Out-Null
        $tmp = $destination + '.download'
        Copy-Item -LiteralPath $source -Destination $tmp -Force
        $sha = Get-Sha256 $tmp
        if ($sha -ne $spec.Sha256) {
            Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
            throw ('Checksum mismatch after extracting ' + $spec.Relative)
        }
        Move-Item -LiteralPath $tmp -Destination $destination -Force
        Write-Host ('[models] installed ' + $spec.Relative)
    }

    Remove-Item -LiteralPath $extractDir -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $archivePath -Force -ErrorAction SilentlyContinue
}

$silero = @{
    Relative = 'app\src\main\assets\sherpa\silero_vad.onnx'
    Sha256 = '9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6'
}

$streamSpecs = @(
    @{
        Relative = 'app\src\main\assets\sherpa\encoder.int8.onnx'
        Sha256 = 'db6f51551762e40e549166fe041ea3e45464370b595e9ad23f06478ec3794fbb'
    },
    @{
        Relative = 'app\src\main\assets\sherpa\decoder.int8.onnx'
        Sha256 = '4b618d383af304cfae281dbf0a53e8bf442c2f0502256cd5694bd6567ebdd834'
    },
    @{
        Relative = 'app\src\main\assets\sherpa\joiner.int8.onnx'
        Sha256 = 'bdda356d6f9b8c2d7cee9ee0e26075fa537490f7fd06520be408d287073667b9'
    },
    @{
        Relative = 'app\src\main\assets\sherpa\tokens.txt'
        Sha256 = 'a8e0e4ec53810e433789b54a5c0134a7eaa2ffca595a6334d54c00da858841d3'
    }
)

$senseSpecs = @(
    @{
        Relative = 'app\src\main\assets\sherpa\sensevoice\model.int8.onnx'
        Sha256 = 'c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51'
    },
    @{
        Relative = 'app\src\main\assets\sherpa\sensevoice\tokens.txt'
        Sha256 = 'f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc'
    }
)

$allSpecs = @($silero) + @($streamSpecs) + @($senseSpecs)

if ($CheckOnly) {
    $missingCount = 0
    foreach ($spec in $allSpecs) {
        $path = Join-Path $Root $spec.Relative
        $item = Get-Item -LiteralPath $path -ErrorAction SilentlyContinue
        if ($null -eq $item -or $item.PSIsContainer) {
            Write-Host ('[MISSING] model ' + $spec.Relative + ' - file not found')
            $missingCount++
            continue
        }
        if ($item.Length -eq 0) {
            Write-Host ('[MISSING] model ' + $spec.Relative + ' - file is empty')
            $missingCount++
            continue
        }
        $sha = Get-Sha256 $path
        if ($sha -ne $spec.Sha256) {
            Write-Host ('[MISSING] model ' + $spec.Relative + ' - sha256 mismatch (got ' + $sha + ')')
            $missingCount++
            continue
        }
        Write-Host ('[OK]      model ' + $spec.Relative + ' - ' + $item.Length + ' bytes, sha256 verified')
    }
    if ($missingCount -gt 0) {
        Write-Host ('[models] ' + $missingCount + ' of ' + $allSpecs.Count + ' model assets are missing; run build.cmd to download them automatically.')
        exit 1
    }
    Write-Host ('[models] all ' + $allSpecs.Count + ' model assets are ready.')
    exit 0
}

if (-not (Test-Asset $silero)) {
    $destination = Join-Path $Root $silero.Relative
    Save-VerifiedDownload -Url ($releaseBase + '/silero_vad.onnx') -Destination $destination -ExpectedSha256 $silero.Sha256
    Write-Host ('[models] installed ' + $silero.Relative)
}

if ($SileroVadOnly) {
    Write-Host '[models] Silero VAD is ready.'
    exit 0
}

Ensure-FromArchive -Specs $streamSpecs -ArchiveUrl ($releaseBase + '/sherpa-onnx-streaming-zipformer-small-bilingual-zh-en-2023-02-16.tar.bz2') -ArchiveName 'streaming-zipformer-small-bilingual-zh-en-2023-02-16.tar.bz2'
Ensure-FromArchive -Specs $senseSpecs -ArchiveUrl ($releaseBase + '/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17.tar.bz2') -ArchiveName 'sense-voice-zh-en-ja-ko-yue-2024-07-17.tar.bz2'

Write-Host '[models] all sherpa model assets are ready.'
exit 0
