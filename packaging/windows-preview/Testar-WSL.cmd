@echo off
setlocal
cd /d "%~dp0" || exit /b 1
echo Testando o ray-task na distribuicao padrao do WSL...
"%SystemRoot%\System32\wsl.exe" --exec python3 ./test-wsl.py ./ray-task.exe
set "result=%errorlevel%"
if not "%result%"=="0" echo Falha no teste. Consulte LEIA-ME.txt para testar pela distribuicao dos agentes.
pause
exit /b %result%
