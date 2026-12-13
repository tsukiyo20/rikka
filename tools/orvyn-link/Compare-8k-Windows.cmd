@echo off
setlocal
pushd "%~dp0" || exit /b 1
echo Orvyn 8 kHz loopback comparison. No network peer required.
echo Allow about 45 seconds. The second run can use one CPU core.
orvyn-link.exe --8k-tokio loopback > Orvyn-8k-results.txt 2>&1
set "first=%errorlevel%"
orvyn-link.exe --8k loopback >> Orvyn-8k-results.txt 2>&1
set "second=%errorlevel%"
type Orvyn-8k-results.txt
echo Results saved in Orvyn-8k-results.txt
popd
pause
if not "%first%"=="0" exit /b %first%
exit /b %second%
