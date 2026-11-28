@echo off
rem Makes the test-signed driver package in driver\pkg: checks the INF, makes
rem the catalogue and signs both files with a self-made test certificate,
rem which it creates and trusts on first use (chapter 70 §5.3).
setlocal
call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\Tools\VsDevCmd.bat" -arch=amd64 >nul
set KIT=C:\Program Files (x86)\Windows Kits\10
set PKG=%CD%\driver\pkg
if exist "%PKG%" rmdir /s /q "%PKG%"
mkdir "%PKG%"
copy /y driver\cachyqvad\out\cachyqvad.sys "%PKG%" >nul
copy /y driver\cachyqvad\out\cachyqvad.inf "%PKG%" >nul
rem Stamp the INF with a version that rises with the build time (make driver
rem passes driver\vm\driver-version.sh's output in CACHYQ_DRIVER_VERSION), not the
rem WDK's own "*", which is not monotonic: a plain install over an older package
rem then does not rebind the device.
if "%CACHYQ_DRIVER_VERSION%"=="" (echo set CACHYQ_DRIVER_VERSION to A.B.C.D, e.g. from driver\vm\driver-version.sh, or run make driver& exit /b 2)
"%KIT%\bin\10.0.26100.0\x64\stampinf.exe" -f "%PKG%\cachyqvad.inf" -d * -v %CACHYQ_DRIVER_VERSION%
if errorlevel 1 (echo stampinf failed: the INF keeps the WDK's version& exit /b 1)
echo driver version %CACHYQ_DRIVER_VERSION%
powershell -NoProfile -Command "$c = Get-ChildItem Cert:\LocalMachine\My | Where-Object { $_.Subject -eq 'CN=CachyQ Test Driver Signing' } | Select-Object -First 1; if (-not $c) { $c = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=CachyQ Test Driver Signing' -CertStoreLocation Cert:\LocalMachine\My -NotAfter (Get-Date).AddYears(5); 'made a test certificate' }; Export-Certificate -Cert $c -FilePath 'driver\cachyq-test.cer' | Out-Null"
rem Trust it as a root and as a publisher. The publisher store often refuses
rem (or silently ignores) the certificate for some seconds after it is made,
rem so that step is tried until the store shows it.
certutil -addstore Root driver\cachyq-test.cer >nul
set TRIES=0
:trust
certutil -addstore TrustedPublisher driver\cachyq-test.cer >nul 2>&1
certutil -store TrustedPublisher | findstr /c:"CachyQ Test Driver Signing" >nul && goto trusted
set /a TRIES+=1
if %TRIES% geq 20 (echo the test certificate is NOT a trusted publisher: the driver will not install& goto trusted)
powershell -NoProfile -Command "Start-Sleep -Seconds 3"
goto trust
:trusted
"%KIT%\Tools\10.0.26100.0\x64\infverif.exe" /v /w "%PKG%\cachyqvad.inf" >nul
echo infverif exit=%errorlevel%
"%KIT%\bin\10.0.26100.0\x86\Inf2Cat.exe" /driver:"%PKG%" /os:10_X64 /uselocaltime >nul
echo inf2cat exit=%errorlevel%
"%KIT%\bin\10.0.26100.0\x64\signtool.exe" sign /q /fd sha256 /sm /s My /n "CachyQ Test Driver Signing" "%PKG%\cachyqvad.sys" "%PKG%\cachyqvad.cat"
echo sign exit=%errorlevel%
