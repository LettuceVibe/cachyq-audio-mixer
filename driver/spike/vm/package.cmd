@echo off
setlocal
call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\Tools\VsDevCmd.bat" -arch=amd64 >nul
set KIT=C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0
set PKG=C:\cachyq-w2\pkg
if exist %PKG% rmdir /s /q %PKG%
mkdir %PKG%
copy /y C:\cachyq-w2\driver\spike\out\cachyqvad.sys %PKG% >nul
copy /y C:\cachyq-w2\driver\spike\out\cachyqvad.inf %PKG% >nul
powershell -NoProfile -Command "$c = Get-ChildItem Cert:\LocalMachine\My | Where-Object { $_.Subject -eq 'CN=CachyQ Test Driver Signing' } | Select-Object -First 1; if (-not $c) { $c = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=CachyQ Test Driver Signing' -CertStoreLocation Cert:\LocalMachine\My -NotAfter (Get-Date).AddYears(5); Export-Certificate -Cert $c -FilePath C:\cachyq-w2\cachyq-test.cer | Out-Null; certutil -addstore Root C:\cachyq-w2\cachyq-test.cer | Out-Null; certutil -addstore TrustedPublisher C:\cachyq-w2\cachyq-test.cer | Out-Null; 'made and trusted a test certificate' }"
"C:\Program Files (x86)\Windows Kits\10\Tools\10.0.26100.0\x64\infverif.exe" /v /w %PKG%\cachyqvad.inf
echo infverif exit=%errorlevel%
"%KIT%\x86\Inf2Cat.exe" /driver:%PKG% /os:10_X64 /uselocaltime
"%KIT%\x64\signtool.exe" sign /q /fd sha256 /sm /s My /n "CachyQ Test Driver Signing" %PKG%\cachyqvad.sys %PKG%\cachyqvad.cat
echo sign exit=%errorlevel%
dir /b %PKG%
