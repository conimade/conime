[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('tc', 'sc', 'tc_sc', 'sc_tc')]
    [string]$Mode
)

$ErrorActionPreference = 'Stop'
$key = 'HKCU:\Software\Conime\IME'
if (-not (Test-Path $key)) {
    New-Item -Path $key -Force | Out-Null
}
Set-ItemProperty -Path $key -Name ScriptMode -Value $Mode

$descriptions = @{
    'tc'    = '繁体显示 + 繁体输出（默认）'
    'sc'    = '简体显示 + 简体输出'
    'tc_sc' = '繁体显示 + 简体输出'
    'sc_tc' = '简体显示 + 繁体输出'
}
Write-Host ('已设置 Conime 简繁模式为 ' + $Mode + '：' + $descriptions[$Mode])
Write-Host '下次激活 Conime 输入法（切换输入法或重启目标程序）后生效。'
