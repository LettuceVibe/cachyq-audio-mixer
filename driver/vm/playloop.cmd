@echo off
rem Reopens the test player on the endpoint named like %1 until the file "stop" exists here.
rem Run from the repository's root in the test VM, with CACHYQ_TEST_DRIVER=1.
:again
if exist stop exit /b 0
target\debug\cachyq-vadctl.exe wait-active %1 60000 play %1 600000 >nul 2>&1
goto again
