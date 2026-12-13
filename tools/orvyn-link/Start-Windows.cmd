@echo off
setlocal
pushd "%~dp0" || exit /b 1
echo Orvyn - synthetic events only. Keep the Mac host running.
orvyn-link.exe join . > Windows-results.txt 2>&1
set "result=%errorlevel%"
type Windows-results.txt
echo Results saved in Windows-results.txt
popd
pause
exit /b %result%
