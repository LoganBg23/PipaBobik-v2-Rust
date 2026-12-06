@echo off
chcp 65001 >nul
cd /d "%~dp0"
if not exist "%~dp0PipaBobik.exe" (
  echo Не знайдено PipaBobik.exe. Спочатку розпакуйте весь архів, а потім запустіть install.bat.
  pause
  exit /b 1
)
start "" "%~dp0PipaBobik.exe" --install
