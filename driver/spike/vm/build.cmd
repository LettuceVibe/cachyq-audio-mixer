@echo off
call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\Tools\VsDevCmd.bat" -arch=amd64 >nul
cd /d C:\cachyq-w2\driver\spike
msbuild spike.vcxproj /nologo /v:m /p:Configuration=Release /p:Platform=x64
