@echo off
setlocal
pushd "%~dp0" || exit /b 1
echo Rikka 8 kHz loopback comparison. No network peer required.
echo Allow about 45 seconds. The second run can use one CPU core.
rikka-link.exe --8k-tokio loopback > Rikka-8k-results.txt 2>&1
set "first=%errorlevel%"
rikka-link.exe --8k loopback >> Rikka-8k-results.txt 2>&1
set "second=%errorlevel%"
type Rikka-8k-results.txt
echo Results saved in Rikka-8k-results.txt
popd
pause
if not "%first%"=="0" exit /b %first%
exit /b %second%
