@echo off
rem devcon.cmd install | update | remove | restart : the root device Root\cachyqvad.
set DEVCON="C:\Program Files (x86)\Windows Kits\10\Tools\10.0.26100.0\x64\devcon.exe"
if "%1"=="install" %DEVCON% install driver\pkg\cachyqvad.inf Root\cachyqvad
if "%1"=="update"  %DEVCON% update driver\pkg\cachyqvad.inf Root\cachyqvad
if "%1"=="remove"  %DEVCON% remove Root\cachyqvad
if "%1"=="restart" %DEVCON% restart Root\cachyqvad
