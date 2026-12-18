@echo off
rem Runs %RICOCHET_SESSION%\line.txt in PowerShell, then brings its state back.
if not exist "%RICOCHET_SESSION%\line.txt" (
    echo inps: type a PowerShell command after it
    exit /b 1
)
del "%RICOCHET_SESSION%\state.cmd" 2>nul
"%RICOCHET_PS%" -NoLogo -NoProfile -Command "& ([ScriptBlock]::Create([IO.File]::ReadAllText($env:RICOCHET_SHELL + '\borrow.ps1')))"
set "RICOCHET_CODE=%ERRORLEVEL%"
if exist "%RICOCHET_SESSION%\state.cmd" call "%RICOCHET_SHELL%\apply.cmd"
del "%RICOCHET_SESSION%\line.txt" "%RICOCHET_SESSION%\state.cmd" 2>nul
(set RICOCHET_CODE=) & exit /b %RICOCHET_CODE%
