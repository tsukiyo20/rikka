@echo off
setlocal
pushd "%~dp0" || exit /b 1
echo Rikka Link - synthetic rate sweep. Keep both computers awake.
echo The full run takes about 12 minutes and can use a CPU core while sending.
rikka-link.exe --sweep join .
set "result=%errorlevel%"
if "%result%"=="0" echo Open sweep-client.summary.csv in this folder for the results.
if not "%result%"=="0" echo Save the message above and any sweep-client.jsonl file for diagnosis.
popd
pause
exit /b %result%
