param(
    [string]$Root = '',
    [ValidateSet('windows', 'android')]
    [string]$Target = 'windows',
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

if (-not $Root) {
    $Root = Split-Path -Parent $PSScriptRoot
}
$Root = (Resolve-Path -LiteralPath $Root).Path

$rawDir = Join-Path $Root 'models\raw'
$outDir = Join-Path $Root 'dist\models'
$optimizer = Join-Path $Root 'scripts\optimize_onnx.py'
$requirements = Join-Path $Root 'scripts\requirements-build.txt'
$venvDir = Join-Path $Root 'rust\target\model-cache\onnx-optimize-venv'

function Invoke-NativeQuiet {
    param(
        [string]$Exe,
        [string[]]$Arguments
    )
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        & $Exe @Arguments 2>&1 | Out-Null
        return $LASTEXITCODE
    } catch {
        return 1
    } finally {
        $ErrorActionPreference = $previous
    }
}

function Invoke-PythonCommand {
    param(
        [string]$Python,
        [string[]]$Arguments,
        [switch]$Quiet
    )
    $previous = $ErrorActionPreference
    $previousEncoding = $env:PYTHONIOENCODING
    $previousUtf8 = $env:PYTHONUTF8
    $ErrorActionPreference = 'Continue'
    $env:PYTHONIOENCODING = 'utf-8'
    $env:PYTHONUTF8 = '1'
    try {
        if ($Quiet) {
            & $Python @Arguments 2>&1 | Out-Null
        } else {
            & $Python @Arguments 2>&1 | ForEach-Object { Write-Host $_ }
        }
        return [int]$LASTEXITCODE
    } catch {
        if (-not $Quiet) {
            Write-Host ('[WARN] failed to run ' + $Python + ': ' + $_.Exception.Message)
        }
        return 1
    } finally {
        $ErrorActionPreference = $previous
        $env:PYTHONIOENCODING = $previousEncoding
        $env:PYTHONUTF8 = $previousUtf8
    }
}

function Test-PythonModules {
    param([string]$Python)
    if (-not $Python) { return $false }
    if (-not (Test-Path -LiteralPath $Python -PathType Leaf)) { return $false }
    $code = Invoke-NativeQuiet -Exe $Python -Arguments @('-c', 'import onnx, onnxruntime')
    return ($code -eq 0)
}

function Get-PythonMajorMinor {
    param([string]$Python)
    if (-not $Python) { return $null }
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $out = @(& $Python -c "import sys;print(str(sys.version_info[0]) + '.' + str(sys.version_info[1]))" 2>$null)
        if ($LASTEXITCODE -ne 0 -or $out.Count -eq 0) { return $null }
        $line = ($out | Where-Object { $_ } | Select-Object -Last 1)
        if ($line) {
            $text = $line.ToString().Trim()
            if ($text -match '^\d+\.\d+$') {
                return $text
            }
        }
    } catch {
    } finally {
        $ErrorActionPreference = $previous
    }
    return $null
}

function Find-SystemPython {
    $cmd = Get-Command python -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($cmd -and $cmd.Source) {
        return $cmd.Source
    }
    $py = Get-Command py -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($py) {
        $previous = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        try {
            $resolved = & $py.Source -3 -c 'import sys;print(sys.executable)' 2>$null
            if ($LASTEXITCODE -eq 0 -and $resolved) {
                $line = @($resolved | Where-Object { $_ } | Select-Object -Last 1)[0]
                if ($line) { return $line.ToString().Trim() }
            }
        } catch {
        } finally {
            $ErrorActionPreference = $previous
        }
    }
    return $null
}

function Find-Uv {
    $cmd = Get-Command uv -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($cmd -and $cmd.Source) {
        return $cmd.Source
    }
    $candidates = @(
        (Join-Path $env:USERPROFILE '.local\bin\uv.exe'),
        (Join-Path $env:USERPROFILE '.cargo\bin\uv.exe')
    )
    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            return $candidate
        }
    }
    return $null
}

function Resolve-OptimizePython {
    $system = Find-SystemPython
    if ($system) {
        if (Test-PythonModules -Python $system) {
            Write-Host ('[optimize-models] using Python: ' + $system)
            return $system
        }
        $versionText = Get-PythonMajorMinor -Python $system
        $major = -1
        $minor = -1
        if ($versionText) {
            $parts = $versionText.Split('.')
            if ($parts.Count -eq 2) {
                $major = [int]$parts[0]
                $minor = [int]$parts[1]
            }
        }
        $tooNew = ($major -gt 3) -or ($major -eq 3 -and $minor -ge 14)
        if ($tooNew) {
            Write-Host ('[WARN] system Python ' + $versionText + ' has no compatible onnx/onnxruntime wheels for the locked requirements; falling back to uv-managed Python 3.12.')
        } else {
            Write-Host ('[optimize-models] onnx/onnxruntime missing for ' + $system + '; installing requirements...')
            $code = Invoke-PythonCommand -Python $system -Arguments @('-m', 'pip', 'install', '--quiet', '--disable-pip-version-check', '-r', $requirements) -Quiet
            if ($code -eq 0 -and (Test-PythonModules -Python $system)) {
                Write-Host ('[optimize-models] using Python: ' + $system)
                return $system
            }
            Write-Host ('[WARN] system Python cannot provide compatible onnx/onnxruntime wheels (exit ' + $code + '); falling back to uv-managed Python 3.12.')
        }
    } else {
        Write-Host '[WARN] no system Python was found; falling back to uv-managed Python 3.12.'
    }

    $uv = Find-Uv
    if (-not $uv) {
        Write-Host '[WARN] uv was not found; cannot create the fallback Python environment.'
        return $null
    }
    $venvPython = Join-Path $venvDir 'Scripts\python.exe'
    if (-not (Test-Path -LiteralPath $venvPython -PathType Leaf)) {
        Write-Host ('[optimize-models] creating uv Python 3.12 venv: ' + $venvDir)
        $code = Invoke-PythonCommand -Python $uv -Arguments @('venv', '--python', '3.12', $venvDir)
        if ($code -ne 0 -or -not (Test-Path -LiteralPath $venvPython -PathType Leaf)) {
            Write-Host ('[WARN] failed to create uv Python 3.12 venv (exit ' + $code + ').')
            return $null
        }
    }
    if (-not (Test-PythonModules -Python $venvPython)) {
        Write-Host '[optimize-models] installing requirements into uv venv...'
        $code = Invoke-PythonCommand -Python $uv -Arguments @('pip', 'install', '--python', $venvPython, '--quiet', '-r', $requirements)
        if ($code -ne 0 -or -not (Test-PythonModules -Python $venvPython)) {
            Write-Host ('[WARN] failed to install onnx/onnxruntime into uv venv (exit ' + $code + ').')
            return $null
        }
    }
    Write-Host ('[optimize-models] using Python: ' + $venvPython)
    return $venvPython
}

function Copy-RawModel {
    param(
        [string]$Source,
        [string]$Destination,
        [string]$RelativePath
    )
    $stamp = $Destination + '.stamp'
    if (Test-Path -LiteralPath $stamp) {
        Remove-Item -LiteralPath $stamp -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path -LiteralPath $Destination) {
        Remove-Item -LiteralPath $Destination -Force -ErrorAction SilentlyContinue
    }
    Copy-Item -LiteralPath $Source -Destination $Destination -Force
    Write-Host ('[WARN] using raw fallback model: ' + $RelativePath)
}

if (-not (Test-Path -LiteralPath $optimizer -PathType Leaf)) {
    Write-Host ('[WARN] missing optimizer script: ' + $optimizer + '; copying raw models as fallback.')
}
if (-not (Test-Path -LiteralPath $rawDir -PathType Container)) {
    Write-Host ('[WARN] raw model directory not found: ' + $rawDir)
    exit 0
}

$python = $null
if (Test-Path -LiteralPath $optimizer -PathType Leaf) {
    $python = Resolve-OptimizePython
    if (-not $python) {
        Write-Host '[WARN] no Python environment with onnx/onnxruntime is available; copying raw models as fallback.'
    }
}

New-Item -ItemType Directory -Path $outDir -Force | Out-Null
$rawFiles = @(Get-ChildItem -LiteralPath $rawDir -Recurse -File)
if ($rawFiles.Count -eq 0) {
    Write-Host ('[WARN] no model files found under ' + $rawDir)
    exit 0
}

$optimizedCount = 0
$fallbackCount = 0
$copiedCount = 0
foreach ($file in $rawFiles) {
    if ($file.Name -match '(?i)\.(stamp|download)$' -or $file.Name -match '(?i)\.tmp\.onnx$') {
        continue
    }
    $relative = $file.FullName.Substring($rawDir.Length)
    if ($relative.StartsWith('\') -or $relative.StartsWith('/')) {
        $relative = $relative.Substring(1)
    }
    $destination = Join-Path $outDir $relative
    $destinationDir = Split-Path -Parent $destination
    New-Item -ItemType Directory -Path $destinationDir -Force | Out-Null

    if ($file.Extension -ieq '.onnx') {
        if (-not $python -or -not (Test-Path -LiteralPath $optimizer -PathType Leaf)) {
            Copy-RawModel -Source $file.FullName -Destination $destination -RelativePath $relative
            $fallbackCount++
            continue
        }
        Write-Host ('[optimize-models] optimizing ' + $relative)
        $args = @($optimizer, '--input', $file.FullName, '--output', $destination, '--target', $Target)
        if ($Force) {
            $args += '--force'
        }
        $exitCode = Invoke-PythonCommand -Python $python -Arguments $args
        if ($exitCode -ne 0 -or -not (Test-Path -LiteralPath $destination -PathType Leaf)) {
            Write-Host ('[WARN] optimize_onnx.py failed (exit ' + $exitCode + ') for ' + $relative + '; falling back to raw model.')
            Copy-RawModel -Source $file.FullName -Destination $destination -RelativePath $relative
            $fallbackCount++
        } else {
            $optimizedCount++
        }
    } else {
        Copy-Item -LiteralPath $file.FullName -Destination $destination -Force
        $copiedCount++
    }
}

Write-Host ('[optimize-models] done: optimized=' + $optimizedCount + ', fallback=' + $fallbackCount + ', copied=' + $copiedCount + ', output=' + $outDir)
exit 0
