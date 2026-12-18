Unicode true
RequestExecutionLevel user
ManifestSupportedOS all
SetCompressor /SOLID lzma
!include MUI2.nsh
!include x64.nsh

!if "${ARCH}" == "arm64"
  !define MACHINE `${IsNativeARM64}`
!else if "${ARCH}" == "x64"
  !define MACHINE `${IsNativeAMD64}`
!else
  !error "ARCH must be arm64 or x64"
!endif

!define ROOT "$LOCALAPPDATA\Programs\nisaba"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\nisaba"
!define LINK "$SMPROGRAMS\nisaba.lnk"

!include associations.nsh

!define MUI_ICON "${PAYLOAD}/nisaba.ico"
!define MUI_UNICON "${PAYLOAD}/nisaba.ico"
Name "nisaba (${ARCH})"
OutFile "${OUTPUT}"
InstallDir "${ROOT}"
VIProductVersion "${NUMERIC_VERSION}"
VIAddVersionKey "ProductName" "nisaba"
VIAddVersionKey "FileDescription" "nisaba setup (${ARCH})"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Copyright Tokyo Rights Service Inc. and nisaba contributors"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_LINK "$(ChooseDefaults)"
!define MUI_FINISHPAGE_LINK_LOCATION "ms-settings:defaultapps?registeredAppUser=nisaba"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Japanese"
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "Korean"

LangString ChooseDefaults ${LANG_ENGLISH} "Choose default apps in Windows Settings"
LangString ChooseDefaults ${LANG_JAPANESE} "Windows の設定で既定のアプリを選ぶ"
LangString ChooseDefaults ${LANG_SIMPCHINESE} "在 Windows 设置中选择默认应用"
LangString ChooseDefaults ${LANG_KOREAN} "Windows 설정에서 기본 앱 선택"
LangString WrongCPU ${LANG_ENGLISH} "This installer requires ${ARCH} Windows. Choose the download for your PC."
LangString WrongCPU ${LANG_JAPANESE} "このインストーラーは ${ARCH} 版 Windows 専用です。お使いの PC に合う版を選んでください。"
LangString WrongCPU ${LANG_SIMPCHINESE} "此安装程序仅适用于 ${ARCH} 版 Windows。请选择与电脑匹配的版本。"
LangString WrongCPU ${LANG_KOREAN} "이 설치 프로그램은 ${ARCH} Windows 전용입니다. PC에 맞는 버전을 선택하세요."
LangString Conflict ${LANG_ENGLISH} "nisaba cannot replace an existing file or registration. Check the installation folder and Start menu."
LangString Conflict ${LANG_JAPANESE} "既存のファイルまたは登録情報を保護するため中止しました。インストール先とスタートメニューを確認してください。"
LangString Conflict ${LANG_SIMPCHINESE} "为保护现有文件或注册信息，安装已停止。请检查安装文件夹和开始菜单。"
LangString Conflict ${LANG_KOREAN} "기존 파일이나 등록 정보를 보호하기 위해 설치를 중단했습니다. 설치 폴더와 시작 메뉴를 확인하세요."
LangString Failed ${LANG_ENGLISH} "Close nisaba and check free space and folder permissions before trying again."
LangString Failed ${LANG_JAPANESE} "nisaba を終了し、空き容量とフォルダーのアクセス権を確認してから再試行してください。"
LangString Failed ${LANG_SIMPCHINESE} "请关闭 nisaba，检查可用磁盘空间和文件夹权限，然后重试。"
LangString Failed ${LANG_KOREAN} "nisaba를 닫고 디스크 여유 공간과 폴더 권한을 확인한 후 다시 시도하세요."

Function .onInit
  ; The NSIS bootstrapper itself runs under x86 emulation on both targets.
  ${IfNot} ${MACHINE}
    MessageBox MB_OK|MB_ICONSTOP "$(WrongCPU)" /SD IDOK
    SetErrorLevel 1633
    Quit
  ${EndIf}
  SetShellVarContext current
  ; Keep /D= from redirecting updates into a different directory.
  StrCpy $INSTDIR "${ROOT}"
FunctionEnd

Function un.onInit
  SetShellVarContext current
  ReadRegStr $0 HKCU "${KEY}" "InstallLocation"
  ReadRegStr $1 HKCU "${KEY}" "Owner"
  ${If} $0 != "${ROOT}"
  ${OrIf} $INSTDIR != $0
  ${OrIf} $1 != "nisaba-${ARCH}"
    SetErrorLevel 2
    Quit
  ${EndIf}
FunctionEnd

; Only manage this allowlist. User documents and settings are never installer files.
!macro Payload action
  !insertmacro ${action} "nisaba.exe" "$INSTDIR\nisaba.exe"
  !insertmacro ${action} "ARTWORK.md" "$INSTDIR\ARTWORK.md"
  !insertmacro ${action} "THIRD-PARTY-NOTICES.txt" "$INSTDIR\THIRD-PARTY-NOTICES.txt"
  !insertmacro ${action} "LICENSE" "$INSTDIR\LICENSE"
  !insertmacro ${action} "nisaba.lnk" "${LINK}"
!macroend

!macro Files action
  !insertmacro Payload ${action}
  !insertmacro ${action} "Uninstall.exe" "$INSTDIR\Uninstall.exe"
!macroend

; A missing record or a changed timestamp/size marks a file as unrelated.
!macro Stamp path
  ClearErrors
  GetFileTime "${path}" $1 $2
  FileOpen $3 "${path}" r
  FileSeek $3 0 END $4
  FileClose $3
  StrCpy $5 "$1-$2-$4"
  ${If} ${Errors}
    StrCpy $5 ""
  ${EndIf}
!macroend

!macro Check name path
  ${If} ${FileExists} "${path}"
    ReadRegStr $0 HKCU "${KEY}" "File.${name}"
    !insertmacro Stamp "${path}"
    ${If} $0 == ""
    ${OrIf} $0 != $5
      Goto collision
    ${EndIf}
  ${EndIf}
!macroend

!macro Backup name path
  ${If} ${FileExists} "${path}"
    ClearErrors
    Rename "${path}" "$PLUGINSDIR\old\${name}"
    IfErrors restore
  ${EndIf}
!macroend

!macro Replace name path
  ${If} ${FileExists} "$PLUGINSDIR\new\${name}"
    ClearErrors
    Rename "$PLUGINSDIR\new\${name}" "${path}"
    IfErrors rollback
  ${EndIf}
!macroend

; Save each value before changing it. The stack holds only names we manage.
!macro SaveValue type name
  ClearErrors
  ReadReg${type} $6 HKCU "${KEY}" "${name}"
  Push $6
  ${If} ${Errors}
    Push "Absent"
  ${Else}
    Push "${type}"
  ${EndIf}
  Push "${name}"
  Push "${KEY}"
  ClearErrors
!macroend

!macro SetValue type name value
  !insertmacro SaveValue ${type} "${name}"
  WriteReg${type} HKCU "${KEY}" "${name}" `${value}`
  IfErrors registry_failed
!macroend

!macro Record name path
  ${If} ${FileExists} "${path}"
    !insertmacro Stamp "${path}"
    StrCmp $5 "" registry_failed
    !insertmacro SetValue Str "File.${name}" "$5"
  ${Else}
    ReadRegStr $0 HKCU "${KEY}" "File.${name}"
    ${If} $0 != ""
      !insertmacro SaveValue Str "File.${name}"
      DeleteRegValue HKCU "${KEY}" "File.${name}"
      IfErrors registry_failed
    ${EndIf}
  ${EndIf}
!macroend

!macro Undo name path
  ${IfNot} ${FileExists} "$PLUGINSDIR\new\${name}"
    Delete "${path}"
  ${EndIf}
!macroend

!macro Restore name path
  ${If} ${FileExists} "$PLUGINSDIR\old\${name}"
    Rename "$PLUGINSDIR\old\${name}" "${path}"
  ${EndIf}
!macroend

Section "nisaba"
  ReadRegStr $0 HKCU "${KEY}" "Owner"
  ReadRegStr $1 HKCU "${KEY}" "InstallLocation"
  ReadRegStr $2 HKCU "${KEY}" "DisplayName"
  ${If} $0 == ""
    ${If} $1 != ""
    ${OrIf} $2 != ""
      Goto collision
    ${EndIf}
  ${ElseIf} $0 != "nisaba-${ARCH}"
  ${OrIf} $1 != $INSTDIR
    Goto collision
  ${EndIf}
  !insertmacro CheckAssociations
  !insertmacro Files Check

  InitPluginsDir
  ClearErrors
  CreateDirectory "$PLUGINSDIR\old"
  CreateDirectory "$INSTDIR"
  CreateDirectory "$SMPROGRAMS"
  SetOutPath "$PLUGINSDIR\new"
  File "${PAYLOAD}/nisaba.exe"
  File "${PAYLOAD}/THIRD-PARTY-NOTICES.txt"
  File "${PAYLOAD}/ARTWORK.md"
  File "${PAYLOAD}/LICENSE"
  WriteUninstaller "$PLUGINSDIR\new\Uninstall.exe"
  SetOutPath "$INSTDIR"
  IfErrors failed

  !insertmacro Files Backup
  ClearErrors
  CreateShortcut "$PLUGINSDIR\new\nisaba.lnk" "$INSTDIR\nisaba.exe"
  IfErrors restore
  !insertmacro Files Replace

  Push "" ; End of the registry undo stack
  !insertmacro SetValue Str "Owner" "nisaba-${ARCH}"
  !insertmacro SetValue Str "InstallLocation" "$INSTDIR"
  !insertmacro SetValue Str "DisplayName" "nisaba (${ARCH})"
  !insertmacro SetValue Str "DisplayVersion" "${VERSION}"
  !insertmacro SetValue Str "DisplayIcon" "$INSTDIR\nisaba.exe,0"
  !insertmacro SetValue Str "UninstallString" '"$INSTDIR\Uninstall.exe"'
  !insertmacro SetValue Str "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  !insertmacro SetValue DWORD "NoModify" 1
  !insertmacro SetValue DWORD "NoRepair" 1
  !insertmacro Files Record
  !insertmacro SetValue Str "AssociationOwner" "$INSTDIR\nisaba.exe"
  !insertmacro Associations AddAssociation
  StrCpy $9 0
  Goto finish_registry

  registry_failed:
    StrCpy $9 1
  finish_registry:
    Pop $R0 ; Registry path. The value name can be empty.
    ${If} $R0 == ""
      ${If} $9 == 0
        Goto done
      ${EndIf}
      !insertmacro PruneAssociations
      EnumRegValue $8 HKCU "${KEY}" 0
      ${If} $8 == ""
        DeleteRegKey /ifempty HKCU "${KEY}"
      ${EndIf}
      Goto rollback
    ${EndIf}
    Pop $7
    Pop $8
    Pop $6
    ${If} $9 == 1
      ${If} $8 == "Absent"
        DeleteRegValue HKCU "$R0" "$7"
      ${ElseIf} $8 == "DWORD"
        WriteRegDWORD HKCU "$R0" "$7" $6
      ${Else}
        WriteRegStr HKCU "$R0" "$7" "$6"
      ${EndIf}
    ${EndIf}
    Goto finish_registry

  collision:
    MessageBox MB_OK|MB_ICONSTOP "$(Conflict)" /SD IDOK
    Abort
  rollback:
    !insertmacro Files Undo
  restore:
    !insertmacro Files Restore
  failed:
    MessageBox MB_OK|MB_ICONSTOP "$(Failed)" /SD IDOK
    Abort
  done:
    !insertmacro NotifyAssociations
SectionEnd

!macro Remove name path
  ${If} ${FileExists} "${path}"
    ReadRegStr $0 HKCU "${KEY}" "File.${name}"
    !insertmacro Stamp "${path}"
    ${If} $0 != ""
    ${AndIf} $0 == $5
      ClearErrors
      Delete "${path}"
      IfErrors locked
    ${EndIf}
  ${EndIf}
!macroend

Section "Uninstall"
  SetOutPath "$TEMP"
  ; Keep the uninstaller and ownership record until deregistration succeeds.
  !insertmacro Payload Remove
  ReadRegStr $2 HKCU "${KEY}" "AssociationOwner"
  ${If} $2 == "$INSTDIR\nisaba.exe"
    !insertmacro Associations RemoveAssociation
    !insertmacro PruneAssociations
    !insertmacro NotifyAssociations
  ${EndIf}
  !insertmacro Remove "Uninstall.exe" "$INSTDIR\Uninstall.exe"
  DeleteRegKey HKCU "${KEY}"
  RMDir "$INSTDIR"
  Goto done
  locked:
    MessageBox MB_OK|MB_ICONSTOP "$(Failed)" /SD IDOK
    Abort
  done:
SectionEnd
