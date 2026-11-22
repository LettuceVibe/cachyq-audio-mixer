@echo off
call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\Tools\VsDevCmd.bat" -arch=amd64 >nul
cd /d C:\cachyq-w2\driver\spike
cl /nologo /W3 /EHsc /O1 spiketool.cpp /Fe:C:\cachyq-w2\spiketool.exe /Fo:C:\cachyq-w2\spiketool.obj /link setupapi.lib ole32.lib
