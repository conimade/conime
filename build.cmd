@echo off
setlocal
chcp 65001 >nul
set "ROOT=%~dp0"
if "%ROOT:~-1%"=="\" set "ROOT=%ROOT:~0,-1%"
set "PS1=%ROOT%\tools\build_gui.ps1"
set "ENSURE=%ROOT%\tools\ensure_sherpa_models.ps1"
set "OPTIMIZE=%ROOT%\tools\optimize_models.ps1"
set "PS_EXE=%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"
if not exist "%PS1%" (
    echo Missing build helper: %PS1%
    exit /b 1
)
if not exist "%ENSURE%" (
    echo Missing model helper: %ENSURE%
    exit /b 1
)
if not exist "%OPTIMIZE%" (
    echo Missing model optimizer: %OPTIMIZE%
    exit /b 1
)

set "CHECK_ONLY=0"
for %%A in (%*) do (
    if /i "%%~A"=="-CheckOnly" set "CHECK_ONLY=1"
)
if "%CHECK_ONLY%"=="1" goto check_only

"%PS_EXE%" -NoProfile -ExecutionPolicy Bypass -File "%ENSURE%" -Root "%ROOT%"
if errorlevel 1 (
    echo Failed to prepare sherpa-onnx model assets.
    exit /b 1
)
"%PS_EXE%" -NoProfile -ExecutionPolicy Bypass -File "%OPTIMIZE%" -Root "%ROOT%" -Target windows
if errorlevel 1 (
    echo Offline model optimization failed unexpectedly; continuing with available models.
)
set "MODEL_EXIT=0"
goto run_gui

:check_only
"%PS_EXE%" -NoProfile -ExecutionPolicy Bypass -File "%ENSURE%" -Root "%ROOT%" -CheckOnly
set "MODEL_EXIT=%ERRORLEVEL%"

:run_gui
"%PS_EXE%" -NoProfile -ExecutionPolicy Bypass -File "%PS1%" %*
set "EXIT_CODE=%ERRORLEVEL%"
if not "%MODEL_EXIT%"=="0" set "EXIT_CODE=1"
exit /b %EXIT_CODE%
