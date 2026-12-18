@echo off
rem Runs %RICOCHET_SESSION%\line.txt in Bash, then brings its state back.
if not defined RICOCHET_BASH (
    echo inbash: Bash was not found
    exit /b 1
)
if not exist "%RICOCHET_SESSION%\line.txt" (
    echo inbash: type a Bash command after it
    exit /b 1
)
del "%RICOCHET_SESSION%\state.txt" "%RICOCHET_SESSION%\state.cmd" 2>nul
"%RICOCHET_BASH%" "%RICOCHET_SHELL%\borrow.sh"
set "RICOCHET_CODE=%ERRORLEVEL%"
if exist "%RICOCHET_SESSION%\state.cmd" call "%RICOCHET_SHELL%\apply.cmd"
del "%RICOCHET_SESSION%\line.txt" "%RICOCHET_SESSION%\state.cmd" 2>nul
(set RICOCHET_CODE=) & exit /b %RICOCHET_CODE%
