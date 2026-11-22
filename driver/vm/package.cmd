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
powershell -NoProfile -Command "$c = Get-ChildItem Cert:\LocalMachine\My | Where-Object { $_.Subject -eq 'CN=CachyQ Test Driver Signing' } | Select-Object -First 1; if (-not $c) { $c = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=CachyQ Test Driver Signing' -CertStoreLocation Cert:\LocalMachine\My -NotAfter (Get-Date).AddYears(5); 'made a test certificate' }; Export-Certificate -Cert $c -FilePath 'driver\cachyq-test.cer' | Out-Null"
rem Trust it as a root and as a publisher. (certutil -addstore TrustedPublisher did nothing when run from this script.)
powershell -NoProfile -Command "Import-Certificate -FilePath 'driver\cachyq-test.cer' -CertStoreLocation Cert:\LocalMachine\Root | Out-Null; Import-Certificate -FilePath 'driver\cachyq-test.cer' -CertStoreLocation Cert:\LocalMachine\TrustedPublisher | Out-Null"
"%KIT%\Tools\10.0.26100.0\x64\infverif.exe" /v /w "%PKG%\cachyqvad.inf" >nul
echo infverif exit=%errorlevel%
"%KIT%\bin\10.0.26100.0\x86\Inf2Cat.exe" /driver:"%PKG%" /os:10_X64 /uselocaltime >nul
echo inf2cat exit=%errorlevel%
"%KIT%\bin\10.0.26100.0\x64\signtool.exe" sign /q /fd sha256 /sm /s My /n "CachyQ Test Driver Signing" "%PKG%\cachyqvad.sys" "%PKG%\cachyqvad.cat"
echo sign exit=%errorlevel%
