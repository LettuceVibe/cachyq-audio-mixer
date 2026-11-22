@echo off
rem Builds cachyqvad.sys. Run from the repository's root in the test VM.
call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\Tools\VsDevCmd.bat" -arch=amd64 >nul
msbuild driver\cachyqvad\cachyqvad.vcxproj /nologo /v:m /p:Configuration=Release /p:Platform=x64
