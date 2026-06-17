# NSIS Script for Spectral Pad Sampler VST3 Installer
Unicode True

!include "MUI2.nsh"

# General Definitions
!define PRODUCT_NAME "Spectral Pad Sampler VST3"
!define PRODUCT_VERSION "3.0.0"
!define PRODUCT_PUBLISHER "IPD Workshop"
!define PRODUCT_WEB_SITE "https://github.com/mantukin/spectral-pad-sampler"
!define OUT_DIR_NAME "releases"

Name "${PRODUCT_NAME}"
OutFile "${OUT_DIR_NAME}\SPS_VST3_Installer.exe"
InstallDir "$PROGRAMFILES64\Common Files\VST3"

# Registry key for install directory
InstallDirRegKey HKLM "Software\${PRODUCT_NAME}" "Install_Dir"

RequestExecutionLevel admin

# UI Settings
!define MUI_ABORTWARNING
!define MUI_ICON "pad-sampler-app\src-tauri\icons\icon.ico"
!define MUI_UNICON "pad-sampler-app\src-tauri\icons\icon.ico"

# Page Settings
!define MUI_WELCOMEPAGE_TITLE_3LINES
!define MUI_FINISHPAGE_TITLE_3LINES
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

# Uninstaller Pages
!define MUI_UNWELCOMEPAGE_TITLE_3LINES
!insertmacro MUI_UNPAGE_WELCOME
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

# Languages
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Russian"

# Installer Section
Section "VST3 Plugin" SecVST3
  SetRegView 64
  SetOutPath "$INSTDIR\PadSampler.vst3"
  
  # Copy the plugin dll and rename it to PadSampler.vst3
  File /oname=PadSampler.vst3 "pad-sampler-vst\target\release\pad_sampler_vst.dll"
  
  # Copy the icon file
  File /oname=icon.ico "pad-sampler-app\src-tauri\icons\icon.ico"

  # Write the install path to registry
  WriteRegStr HKLM "Software\${PRODUCT_NAME}" "Install_Dir" "$INSTDIR"

  # Write the uninstall keys for Windows
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "DisplayName" "${PRODUCT_NAME}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "UninstallString" '"$INSTDIR\PadSampler.vst3\uninstall.exe"'
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "DisplayIcon" '"$INSTDIR\PadSampler.vst3\icon.ico"'
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "Publisher" "${PRODUCT_PUBLISHER}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "URLInfoAbout" "${PRODUCT_WEB_SITE}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" "DisplayVersion" "${PRODUCT_VERSION}"
  
  # Create uninstaller
  WriteUninstaller "$INSTDIR\PadSampler.vst3\uninstall.exe"
  SetRegView 32
SectionEnd

# Uninstaller Section
Section "Uninstall"
  # Delete plugin file, icon, and uninstaller from the installation directory 
  # ($INSTDIR is automatically set to the folder containing uninstall.exe during uninstallation)
  Delete "$INSTDIR\PadSampler.vst3"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\uninstall.exe"
  
  # Remove directory if empty
  RMDir "$INSTDIR"

  # Remove registry keys (both 32-bit and 64-bit views just in case)
  SetRegView 64
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}"
  DeleteRegKey HKLM "Software\${PRODUCT_NAME}"
  
  SetRegView 32
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}"
  DeleteRegKey HKLM "Software\${PRODUCT_NAME}"
SectionEnd
