param(
    [ValidateSet('1', '2', '3')]
    [string]$Choice = ''
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

function Show-ChoiceDialog {
    $form = New-Object System.Windows.Forms.Form
    $form.Text = 'Conime 构建'
    $form.ClientSize = New-Object System.Drawing.Size(420, 292)
    $form.StartPosition = [System.Windows.Forms.FormStartPosition]::CenterScreen
    $form.FormBorderStyle = [System.Windows.Forms.FormBorderStyle]::FixedDialog
    $form.MaximizeBox = $false
    $form.MinimizeBox = $false
    $form.TopMost = $true
    $form.Font = New-Object System.Drawing.Font('Microsoft YaHei UI', 10)
    $form.BackColor = [System.Drawing.Color]::White

    $title = New-Object System.Windows.Forms.Label
    $title.Text = '请选择要构建的目标：'
    $title.AutoSize = $true
    $title.Location = New-Object System.Drawing.Point(24, 20)
    $title.Font = New-Object System.Drawing.Font('Microsoft YaHei UI', 11, [System.Drawing.FontStyle]::Bold)
    $form.Controls.Add($title)

    $state = @{ Choice = $null }

    $items = @(
        @{ Number = '1'; Text = '1. 构建 Windows + Android' },
        @{ Number = '2'; Text = '2. 构建 Windows' },
        @{ Number = '3'; Text = '3. 构建 Android' }
    )
    $y = 62
    foreach ($item in $items) {
        $button = New-Object System.Windows.Forms.Button
        $button.Text = $item.Text
        $button.Location = New-Object System.Drawing.Point(24, $y)
        $button.Size = New-Object System.Drawing.Size(372, 46)
        $button.TextAlign = [System.Drawing.ContentAlignment]::MiddleLeft
        $button.Padding = New-Object System.Windows.Forms.Padding(12, 0, 0, 0)
        $button.BackColor = [System.Drawing.Color]::White
        $button.UseVisualStyleBackColor = $false
        $number = $item.Number
        $button.Add_Click({
            $state.Choice = $number
            $form.Close()
        }.GetNewClosure())
        $form.Controls.Add($button)
        $y += 54
    }

    $cancel = New-Object System.Windows.Forms.Button
    $cancel.Text = '取消'
    $cancel.Location = New-Object System.Drawing.Point(316, 238)
    $cancel.Size = New-Object System.Drawing.Size(80, 34)
    $cancel.DialogResult = [System.Windows.Forms.DialogResult]::Cancel
    $form.Controls.Add($cancel)
    $form.CancelButton = $cancel

    [void]$form.ShowDialog()
    $form.Dispose()
    return $state.Choice
}

function Invoke-Step {
    param(
        [string]$Title,
        [string]$FilePath,
        [object]$Arguments
    )
    Write-Host ''
    Write-Host ('==> ' + $Title) -ForegroundColor Cyan
    & $FilePath @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw ('步骤失败（退出码 ' + $LASTEXITCODE + '）: ' + $Title)
    }
}

function Build-Windows {
    Invoke-Step -Title '构建 Windows（Release + 测试 + MSI）' -FilePath (Join-Path $root 'windows\package_msi.ps1') -Arguments @{ Test = $true }
}

function Build-Android {
    Invoke-Step -Title '构建 Android（assembleDebug）' -FilePath (Join-Path $root 'gradlew.bat') -Arguments @('assembleDebug')
}

$fromGui = -not $Choice
if (-not $Choice) {
    $Choice = Show-ChoiceDialog
}
if (-not $Choice) {
    exit 0
}

$buildWindows = ($Choice -eq '1' -or $Choice -eq '2')
$buildAndroid = ($Choice -eq '1' -or $Choice -eq '3')

try {
    Set-Location -LiteralPath $root
    if ($buildWindows) { Build-Windows }
    if ($buildAndroid) { Build-Android }

    $details = @()
    if ($buildWindows) {
        $msi = Get-ChildItem -LiteralPath (Join-Path $root 'windows\build\dist') -Filter '*.msi' -ErrorAction SilentlyContinue |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if ($msi) { $details += ('MSI: ' + $msi.FullName) }
    }
    if ($buildAndroid) {
        $apk = Join-Path $root 'app\build\outputs\apk\debug\app-debug.apk'
        if (Test-Path -LiteralPath $apk) { $details += ('APK: ' + $apk) }
    }
    $message = '构建完成。'
    if ($details.Count -gt 0) { $message += [Environment]::NewLine + [Environment]::NewLine + ($details -join [Environment]::NewLine) }
    Write-Host ''
    Write-Host $message -ForegroundColor Green
    if ($fromGui) {
        [void][System.Windows.Forms.MessageBox]::Show($message, 'Conime 构建', [System.Windows.Forms.MessageBoxButtons]::OK, [System.Windows.Forms.MessageBoxIcon]::Information)
    }
    exit 0
} catch {
    $message = $_.Exception.Message
    Write-Host ''
    Write-Host ('构建失败: ' + $message) -ForegroundColor Red
    if ($fromGui) {
        [void][System.Windows.Forms.MessageBox]::Show(('构建失败：' + [Environment]::NewLine + $message), 'Conime 构建', [System.Windows.Forms.MessageBoxButtons]::OK, [System.Windows.Forms.MessageBoxIcon]::Error)
    }
    exit 1
}
