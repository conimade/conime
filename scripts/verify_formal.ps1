# Conime 形式化验证统一入口 (PowerShell 5.1 / 7+ 兼容)
# 用法:
#   .\scripts\verify_formal.ps1
#   .\scripts\verify_formal.ps1 -Strict
#   .\scripts\verify_formal.ps1 -Only verus
param(
    [switch]$Strict,
    [ValidateSet('all', 'verus', 'quint')]
    [string]$Only = 'all'
)

$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot
$FormalDir = Join-Path $Root 'formal'
$RustDir = Join-Path $Root 'rust'

function Write-Info([string]$Message) {
    Write-Host "[verify_formal] $Message" -ForegroundColor Cyan
}

function Write-Warn([string]$Message) {
    Write-Host "[verify_formal] WARN: $Message" -ForegroundColor Yellow
}

function Write-Ok([string]$Message) {
    Write-Host "[verify_formal] OK: $Message" -ForegroundColor Green
}

function Find-Tool([string]$Name) {
    $cmd = Get-Command $Name -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($null -ne $cmd) {
        return $cmd.Source
    }
    return $null
}

function Show-InstallGuide([string]$Name) {
    if ($Name -eq 'verus') {
        Write-Warn 'verus 未安装或不在 PATH 中。'
        Write-Host '  安装指引:'
        Write-Host '    1. 从 https://github.com/verus-lang/verus/releases 下载对应平台 release'
        Write-Host '    2. 解压后将 verus 可执行文件所在目录加入 PATH'
        Write-Host '    3. 运行 `verus --version` 确认可用'
    }
    elseif ($Name -eq 'quint') {
        Write-Warn 'quint 未安装或不在 PATH 中。'
        Write-Host '  安装指引:'
        Write-Host '    1. 安装 Node.js 18+'
        Write-Host '    2. 运行 `npm install -g @informalsystems/quint`'
        Write-Host '    3. 运行 `quint --version` 确认可用'
    }
}

$missing = @()
$failed = $false

# ---- Verus ----
if ($Only -eq 'all' -or $Only -eq 'verus') {
    $verus = Find-Tool 'verus'
    if ($null -eq $verus) {
        Show-InstallGuide 'verus'
        $missing += 'verus'
    }
    else {
        Write-Info "检测到 verus: $verus"
        $verifiedFiles = @()
        if (Test-Path $RustDir) {
            $verifiedFiles = @(Get-ChildItem -Path $RustDir -Recurse -File -Filter '*.rs' -ErrorAction SilentlyContinue |
                Where-Object { $_.FullName -match '[\\/]src[\\/]verified[\\/]' })
        }
        if ($verifiedFiles.Count -eq 0) {
            Write-Info '尚未发现 rust/*/src/verified/**/*.rs，跳过 Verus 检查。'
        }
        else {
            foreach ($file in $verifiedFiles) {
                $rel = $file.FullName.Substring($Root.Length).TrimStart('\', '/')
                Write-Info "verus: $rel"
                & $verus --crate-type=lib $file.FullName
                if ($LASTEXITCODE -ne 0) {
                    Write-Warn "Verus 验证失败: $rel (exit $LASTEXITCODE)"
                    $failed = $true
                }
            }
            if (-not $failed) {
                Write-Ok "Verus 检查通过 ($($verifiedFiles.Count) 个文件)。"
            }
        }
    }
}

# ---- Quint ----
if ($Only -eq 'all' -or $Only -eq 'quint') {
    $quint = Find-Tool 'quint'
    if ($null -eq $quint) {
        Show-InstallGuide 'quint'
        $missing += 'quint'
    }
    else {
        Write-Info "检测到 quint: $quint"
        $specs = @()
        if (Test-Path $FormalDir) {
            $specs = @(Get-ChildItem -Path $FormalDir -File -Filter '*.qnt' -ErrorAction SilentlyContinue | Sort-Object Name)
        }
        if ($specs.Count -eq 0) {
            Write-Info 'formal/ 下尚未发现 *.qnt 规约，跳过 Quint 检查。'
        }
        else {
            foreach ($spec in $specs) {
                Write-Info "quint verify: formal/$($spec.Name)"
                & $quint verify $spec.FullName
                if ($LASTEXITCODE -ne 0) {
                    Write-Warn "Quint 验证失败: formal/$($spec.Name) (exit $LASTEXITCODE)"
                    $failed = $true
                }
            }
            if (-not $failed) {
                Write-Ok "Quint 检查通过 ($($specs.Count) 个规约)。"
            }
        }
    }
}

if ($missing.Count -gt 0) {
    Write-Warn "缺少工具: $($missing -join ', ')。已跳过对应验证，不影响 build.cmd。"
    if ($Strict) {
        exit 1
    }
    exit 0
}

if ($failed) {
    exit 1
}

Write-Ok '形式化验证完成。'
exit 0
