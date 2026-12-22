@echo off
rem Sets up OpenXClient and its assistant on this computer from the files beside it (install-assistant.ps1).
rem Asks for administrator rights first, then runs again elevated.
net session >nul 2>&1
if errorlevel 1 (
  set "OXC_SELF=%~f0"
  powershell -NoProfile -Command "Start-Process -Verb RunAs -FilePath $env:OXC_SELF"
  exit /b
)
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install-assistant.ps1"
set "rc=%errorlevel%"
pause
exit /b %rc%
