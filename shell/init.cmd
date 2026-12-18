@echo off
doskey /macros > "%RICOCHET_SESSION%\macros.txt"
doskey inps=call "%RICOCHET_SHELL%\borrow-ps.cmd"
doskey inbash=call "%RICOCHET_SHELL%\borrow-bash.cmd"
prompt $e]133;D$e\$e]133;A$e\$e]9;9;$P$e\%PROMPT%$e]133;B$e\
echo on
