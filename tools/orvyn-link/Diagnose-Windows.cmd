@echo off
setlocal
pushd "%~dp0" || exit /b 1
echo Orvyn local timer and loopback test. No Mac connection needed.
echo Please wait for the report. This may take up to two minutes.
orvyn-link.exe diagnose > Windows-diagnose.txt 2>&1
set "result=%errorlevel%"
type Windows-diagnose.txt
echo Results saved in Windows-diagnose.txt
popd
pause
exit /b %result%
