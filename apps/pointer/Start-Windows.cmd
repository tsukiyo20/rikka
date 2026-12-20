@echo off
cd /d "%~dp0"
powershell.exe -NoProfile -Command "$address = Read-Host 'Mac LAN IPv4'; & '.\rikka-pointer.exe' $address"
pause
