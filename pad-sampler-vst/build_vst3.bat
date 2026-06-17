@echo off
echo Building Pad Sampler VST3 in Release mode...
cargo build --release
if %ERRORLEVEL% neq 0 (
    echo Build failed!
    exit /b %ERRORLEVEL%
)

echo.
echo Packaging VST3 plugin...
set VST3_DIR=C:\Program Files\Common Files\VST3
set PLUGIN_DIR=%VST3_DIR%\PadSampler.vst3

if not exist "%VST3_DIR%" (
    echo VST3 directory not found, creating...
    mkdir "%VST3_DIR%"
)

if not exist "%PLUGIN_DIR%" (
    mkdir "%PLUGIN_DIR%"
)

echo Copying compiled plugin to %PLUGIN_DIR%\PadSampler.vst3 ...
copy /y "target\release\pad_sampler_vst.dll" "%PLUGIN_DIR%\PadSampler.vst3"

if %ERRORLEVEL% neq 0 (
    echo.
    echo WARNING: Failed to copy the plugin to the system VST3 directory.
    echo This usually happens because the terminal does not have Administrator privileges.
    echo Please run this script in an Elevated Command Prompt (Run as Administrator),
    echo or copy the file manually from:
    echo   target\release\pad_sampler_vst.dll
    echo to:
    echo   C:\Program Files\Common Files\VST3\PadSampler.vst3
    echo.
    pause
    exit /b 1
)

echo.
echo SUCCESS! VST3 Plugin successfully compiled and installed.
echo You can now open your DAW and scan for new plugins.
pause
