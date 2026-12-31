@echo off
setlocal
set CSC=%WINDIR%\Microsoft.NET\Framework64\v4.0.30319\csc.exe
if not exist "%CSC%" set CSC=%WINDIR%\Microsoft.NET\Framework\v4.0.30319\csc.exe
if not exist "%CSC%" (
  echo .NET Framework 4.x compiler not found.
  exit /b 1
)
"%CSC%" /nologo /target:winexe /platform:anycpu /optimize+ /codepage:65001 ^
  /out:"%~dp0TypelessFloat.exe" ^
  /win32icon:"%~dp0assets\app.ico" ^
  /win32manifest:"%~dp0src\app.manifest" ^
  /resource:"%~dp0assets\button.png",TypelessFloat.button.png ^
  /reference:System.dll /reference:System.Drawing.dll /reference:System.Windows.Forms.dll ^
  "%~dp0src\FloatButton.cs"
if errorlevel 1 (
  echo Build failed.
  exit /b 1
)
echo Built: %~dp0TypelessFloat.exe
