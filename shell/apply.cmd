@rem Applies state.cmd, which is UTF-8, then restores the code page.
@for /f "tokens=2 delims=:." %%c in ('chcp') do @set "RICOCHET_CP=%%c"
@chcp 65001 >nul
@call "%RICOCHET_SESSION%\state.cmd"
@chcp %RICOCHET_CP% >nul
@set "RICOCHET_CP="
