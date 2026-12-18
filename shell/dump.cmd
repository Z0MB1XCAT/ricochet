@echo off
rem Saves the folder and variables for incmd. /u writes them as UTF-16.
set "RICOCHET_CODE=%ERRORLEVEL%"
"%ComSpec%" /u /d /c "set > "%RICOCHET_SESSION%\env.txt" & cd > "%RICOCHET_SESSION%\cwd.txt""
exit /b %RICOCHET_CODE%
