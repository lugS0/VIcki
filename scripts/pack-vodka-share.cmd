@echo off
setlocal
rem Use Windows PowerShell's built-in modules even when called from PowerShell 7.
set "PSModulePath=%SystemRoot%\System32\WindowsPowerShell\v1.0\Modules"
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0pack-vodka-share.ps1" %*
exit /b %errorlevel%
