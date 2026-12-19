; Mimir-wand の Windows インストーラー。自分のユーザーだけに入れる（管理者権限は不要）。
; アプリ内の更新は、入れたフォルダの exe をそのまま入れ替える。
;
; 作り方: makensis /DVERSION=x.y.z /DSTAGE=配布物を並べたフォルダ /DOUT=出力する exe mimir-wand.nsi

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!ifndef VERSION
  !error "VERSION を /DVERSION=x.y.z で渡してください"
!endif
!ifndef STAGE
  !error "STAGE を /DSTAGE=フォルダ で渡してください"
!endif
!ifndef OUT
  !define OUT "mimir-wand-${VERSION}-windows-x64-setup.exe"
!endif

!define NAME "Mimir-wand"
!define EXE "mimir-wand.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Mimir-wand"
!define MENU_KEY "Software\Classes\*\shell\MimirWand"

Name "${NAME}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Mimir-wand"
InstallDirRegKey HKCU "${UNINST_KEY}" "InstallPath"
BrandingText "${NAME} ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=0 "ProductName" "${NAME}"
VIAddVersionKey /LANG=0 "FileDescription" "${NAME} installer"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "LegalCopyright" "MIT License"

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!define MUI_ICON "..\assets\icon.ico"
!define MUI_UNICON "..\assets\icon.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Japanese"

; 動いている間は exe を書き換えられない。勝手には止めず、閉じてもらう
!macro WaitUntilClosed
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    retry_${__LINE__}:
    ClearErrors
    FileOpen $0 "$INSTDIR\${EXE}" a
    ${If} ${Errors}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Mimir-wand を閉じてから「再試行」を押してください。" /SD IDCANCEL IDRETRY retry_${__LINE__}
      Abort
    ${EndIf}
    FileClose $0
  ${EndIf}
!macroend

Section "Mimir-wand"
  !insertmacro WaitUntilClosed
  SetOutPath "$INSTDIR"
  File "${STAGE}\${EXE}"
  File "${STAGE}\README.md"
  File "${STAGE}\CHANGELOG.md"
  File "${STAGE}\LICENSE"
  File "${STAGE}\THIRD_PARTY_LICENSES.txt"
  SetOutPath "$INSTDIR\docs\images"
  File "${STAGE}\docs\images\hero.webp"
  File "${STAGE}\docs\images\demo.webp"
  SetOutPath "$INSTDIR"

  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Mimir-wand.lnk" "$INSTDIR\${EXE}"

  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "equinox79"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" '"$INSTDIR\${EXE}"'
  WriteRegStr HKCU "${UNINST_KEY}" "InstallPath" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "URLInfoAbout" "https://equinox79.github.io/Mimir-wand/"
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" "$0"

  ; zip 版で右クリックを登録していた人は、入れた方の exe を指すように直す
  ReadRegStr $0 HKCU "${MENU_KEY}" ""
  ${If} $0 != ""
    ExecWait '"$INSTDIR\${EXE}" --register'
  ${EndIf}
SectionEnd

Section "Uninstall"
  !insertmacro WaitUntilClosed
  ; 右クリックは、この場所の exe を指しているときだけ解除する（zip 版の登録は残す）
  ReadRegStr $0 HKCU "${MENU_KEY}\command" ""
  StrLen $1 '"$INSTDIR\'
  StrCpy $2 $0 $1
  ${If} $2 == '"$INSTDIR\'
    ExecWait '"$INSTDIR\${EXE}" --unregister'
  ${EndIf}

  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "ダウンロードしたモデル（数 GB）、設定、改名の履歴も削除しますか？$\n$\n「いいえ」なら残ります。環境変数 MIMIR_WAND_MODELS で指定した場所のモデルは、どちらでも残ります。" /SD IDNO IDNO keep
    RMDir /r "$LOCALAPPDATA\mimir-wand"
    RMDir /r "$APPDATA\mimir-wand"
  keep:

  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\mimir-wand.old.exe"
  Delete "$INSTDIR\mimir-wand.new.exe"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\CHANGELOG.md"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD_PARTY_LICENSES.txt"
  Delete "$INSTDIR\docs\images\hero.webp"
  Delete "$INSTDIR\docs\images\demo.webp"
  RMDir "$INSTDIR\docs\images"
  RMDir "$INSTDIR\docs"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Mimir-wand.lnk"
  DeleteRegKey HKCU "${UNINST_KEY}"
SectionEnd