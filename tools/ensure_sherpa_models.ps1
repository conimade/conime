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
$Root = $Root -replace '^Microsoft\.PowerShell\.Core\\FileSystem::', ''
# Rust std::fs::canonicalize returns \\?\ verbatim paths on Windows; PowerShell
# 5.1 / .NET Framework APIs such as File.OpenRead reject them, so normalize here.
if ($Root.StartsWith('\\?\UNC\')) {
    $Root = '\\' + $Root.Substring(8)
} elseif ($Root.StartsWith('\\?\')) {
    $Root = $Root.Substring(4)
}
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

# 原始模型目录规范（相对仓库根目录）：
#   Windows: models\raw\sherpa\...
#   Android: app\models_raw\sherpa\...
# 优化产物输出目录（保持 sherpa\ 相对子路径）：
#   Windows: dist\models\sherpa\...
#   Android: app\build\generated\assets\optimized_models\sherpa\...
$rawRoots = @('models\raw', 'app\models_raw')

function Get-SpecPath {
    param([hashtable]$Spec, [string]$RootSub)
    return (Join-Path $Root (Join-Path $RootSub $Spec.Relative))
}

function Get-StampPath {
    param([hashtable]$Spec, [string]$RootSub)
    $safe = (($RootSub + '\' + $Spec.Relative) -replace '[\\/:*?"<>|]', '_')
    return (Join-Path $Root ('rust\target\model-cache\stamps\' + $safe + '.stamp'))
}

function Test-Stamp {
    param([hashtable]$Spec, [string]$RootSub)
    if (-not $Spec.Version) {
        return $true
    }
    $stamp = Get-StampPath $Spec $RootSub
    if (-not (Test-Path -LiteralPath $stamp -PathType Leaf)) {
        return $false
    }
    $value = ([System.IO.File]::ReadAllText($stamp)).Trim()
    return ($value -eq $Spec.Version)
}

function Set-Stamp {
    param([hashtable]$Spec, [string]$RootSub)
    if (-not $Spec.Version) {
        return
    }
    $stamp = Get-StampPath $Spec $RootSub
    $dir = Split-Path -Parent $stamp
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
    [System.IO.File]::WriteAllText($stamp, $Spec.Version, [System.Text.UTF8Encoding]::new($false))
}

function Test-Asset {
    param([hashtable]$Spec, [string]$RootSub)
    $path = Get-SpecPath $Spec $RootSub
    $item = Get-Item -LiteralPath $path -ErrorAction SilentlyContinue
    if ($null -eq $item -or $item.PSIsContainer -or $item.Length -le 0) {
        return $false
    }
    if ($Spec.Sha256) {
        $sha = Get-Sha256 $path
        return ($null -ne $sha) -and ($sha -eq $Spec.Sha256)
    }
    if ($Spec.Match) {
        return (Test-Stamp $Spec $RootSub)
    }
    return $true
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
        [string]$ArchiveName,
        [string]$ArchiveSha256
    )
    $missing = @()
    foreach ($rootSub in $rawRoots) {
        foreach ($spec in $Specs) {
            if (-not (Test-Asset $spec $rootSub)) {
                $missing += @{ Spec = $spec; RootSub = $rootSub }
            }
        }
    }
    if ($missing.Count -eq 0) {
        return
    }
    foreach ($entry in $missing) {
        Write-Host ('[models] missing ' + (Join-Path $entry.RootSub $entry.Spec.Relative) + ', fetching ' + $ArchiveName)
    }

    $cacheDir = Join-Path $Root 'rust\target\model-cache'
    New-Item -ItemType Directory -Path $cacheDir -Force | Out-Null
    $archivePath = Join-Path $cacheDir $ArchiveName
    if (Test-Path -LiteralPath $archivePath) {
        $existingSha = Get-Sha256 $archivePath
        if ($existingSha -ne $ArchiveSha256) {
            Remove-Item -LiteralPath $archivePath -Force -ErrorAction SilentlyContinue
        }
    }
    if (-not (Test-Path -LiteralPath $archivePath) -or ((Get-Item -LiteralPath $archivePath).Length -eq 0)) {
        Save-VerifiedDownload -Url $ArchiveUrl -Destination $archivePath -ExpectedSha256 $ArchiveSha256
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
    foreach ($entry in $missing) {
        $spec = $entry.Spec
        $rootSub = $entry.RootSub
        $source = $null
        if ($spec.Match) {
            $matched = @($candidates | Where-Object { $_.Name -match $spec.Match })
            if ($matched.Count -eq 0) {
                throw ('Model file not found in archive ' + $ArchiveName + ': ' + $spec.Relative + ' (pattern ' + $spec.Match + ')')
            }
            if ($matched.Count -gt 1) {
                $matched = @($matched | Sort-Object Length)
            }
            $source = $matched[0].FullName
        } else {
            if (-not $hashed.ContainsKey($spec.Sha256)) {
                throw ('Model file not found in archive ' + $ArchiveName + ': ' + $spec.Relative)
            }
            $source = $hashed[$spec.Sha256]
        }
        $destination = Get-SpecPath $spec $rootSub
        $destDir = Split-Path -Parent $destination
        New-Item -ItemType Directory -Path $destDir -Force | Out-Null
        $tmp = $destination + '.download'
        Copy-Item -LiteralPath $source -Destination $tmp -Force
        if ($spec.Sha256) {
            $sha = Get-Sha256 $tmp
            if ($sha -ne $spec.Sha256) {
                Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
                throw ('Checksum mismatch after extracting ' + $spec.Relative)
            }
        } elseif ((Get-Item -LiteralPath $tmp).Length -le 0) {
            Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
            throw ('Extracted model file is empty: ' + $spec.Relative)
        }
        Move-Item -LiteralPath $tmp -Destination $destination -Force
        Set-Stamp $spec $rootSub
        Write-Host ('[models] installed ' + (Join-Path $rootSub $spec.Relative))
    }

    Remove-Item -LiteralPath $extractDir -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $archivePath -Force -ErrorAction SilentlyContinue
}

$silero = @{
    Relative = 'sherpa\silero_vad.onnx'
    Sha256 = '9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6'
}

$streamArchiveName = 'streaming-zipformer-bilingual-zh-en-2023-02-20.tar.bz2'
$streamArchiveSha256 = '27ffbd9ee24ad186d99acc2f6354d7992b27bcab490812510665fa8f9389c5f8'
$streamSpecs = @(
    @{
        Relative = 'sherpa\encoder.int8.onnx'
        Match = '^encoder.*\.int8\.onnx$'
        Version = $streamArchiveSha256
    },
    @{
        Relative = 'sherpa\decoder.int8.onnx'
        Match = '^decoder.*\.int8\.onnx$'
        Version = $streamArchiveSha256
    },
    @{
        Relative = 'sherpa\joiner.int8.onnx'
        Match = '^joiner.*\.int8\.onnx$'
        Version = $streamArchiveSha256
    },
    @{
        Relative = 'sherpa\tokens.txt'
        Match = '^tokens\.txt$'
        Version = $streamArchiveSha256
    }
)

$senseArchiveName = 'sense-voice-zh-en-ja-ko-yue-int8-2025-09-09.tar.bz2'
$senseArchiveSha256 = '7305f7905bfcf77fa0b39388a313f3da35c68d971661a65475b56fb2162c8e63'
$senseSpecs = @(
    @{
        Relative = 'sherpa\sensevoice\model.int8.onnx'
        Match = '^model.*\.int8\.onnx$'
        Version = $senseArchiveSha256
    },
    @{
        Relative = 'sherpa\sensevoice\tokens.txt'
        Match = '^tokens\.txt$'
        Version = $senseArchiveSha256
    }
)

$allSpecs = @($silero) + @($streamSpecs) + @($senseSpecs)

if ($CheckOnly) {
    $missingCount = 0
    $totalCount = $allSpecs.Count * $rawRoots.Count
    foreach ($rootSub in $rawRoots) {
        foreach ($spec in $allSpecs) {
            $display = Join-Path $rootSub $spec.Relative
            $path = Get-SpecPath $spec $rootSub
            $item = Get-Item -LiteralPath $path -ErrorAction SilentlyContinue
            if ($null -eq $item -or $item.PSIsContainer) {
                Write-Host ('[MISSING] model ' + $display + ' - file not found')
                $missingCount++
                continue
            }
            if ($item.Length -eq 0) {
                Write-Host ('[MISSING] model ' + $display + ' - file is empty')
                $missingCount++
                continue
            }
            if ($spec.Sha256) {
                $sha = Get-Sha256 $path
                if ($sha -ne $spec.Sha256) {
                    Write-Host ('[MISSING] model ' + $display + ' - sha256 mismatch (got ' + $sha + ')')
                    $missingCount++
                    continue
                }
                Write-Host ('[OK]      model ' + $display + ' - ' + $item.Length + ' bytes, sha256 verified')
            } elseif (-not (Test-Stamp $spec $rootSub)) {
                Write-Host ('[MISSING] model ' + $display + ' - outdated or unverified (run build.cmd to install the latest model)')
                $missingCount++
                continue
            } else {
                Write-Host ('[OK]      model ' + $display + ' - ' + $item.Length + ' bytes, archive sha256 verified')
            }
        }
    }
    if ($missingCount -gt 0) {
        Write-Host ('[models] ' + $missingCount + ' of ' + $totalCount + ' model assets are missing; run build.cmd to download them automatically.')
        exit 1
    }
    Write-Host ('[models] all ' + $totalCount + ' model assets are ready.')
    exit 0
}

foreach ($rootSub in $rawRoots) {
    if (-not (Test-Asset $silero $rootSub)) {
        $destination = Get-SpecPath $silero $rootSub
        $destinationDir = Split-Path -Parent $destination
        New-Item -ItemType Directory -Path $destinationDir -Force | Out-Null
        Save-VerifiedDownload -Url ($releaseBase + '/silero_vad.onnx') -Destination $destination -ExpectedSha256 $silero.Sha256
        Write-Host ('[models] installed ' + (Join-Path $rootSub $silero.Relative))
    }
}

if ($SileroVadOnly) {
    Write-Host '[models] Silero VAD is ready.'
    exit 0
}

Ensure-FromArchive -Specs $streamSpecs -ArchiveUrl ($releaseBase + '/sherpa-onnx-streaming-zipformer-bilingual-zh-en-2023-02-20.tar.bz2') -ArchiveName $streamArchiveName -ArchiveSha256 $streamArchiveSha256
Ensure-FromArchive -Specs $senseSpecs -ArchiveUrl ($releaseBase + '/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2025-09-09.tar.bz2') -ArchiveName $senseArchiveName -ArchiveSha256 $senseArchiveSha256

Write-Host '[models] all sherpa model assets are ready.'
exit 0
