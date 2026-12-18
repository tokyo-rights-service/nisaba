; Per-user candidates only. Windows owns the choice of default application.
!include WinCore.nsh
!include StrFunc.nsh
${StrStr}
!define PROGID "Nisaba.Text"
!define PROGKEY "Software\Classes\${PROGID}"
!define CAPABILITIES "Software\nisaba\Capabilities"
!define REGISTERED "Software\RegisteredApplications"

!macro Extension action ext
  !insertmacro ${action} "${CAPABILITIES}\FileAssociations" ".${ext}" "${PROGID}"
  !insertmacro ${action} "Software\Classes\.${ext}\OpenWithProgids" "${PROGID}" ""
!macroend

!macro Associations action
  !insertmacro ${action} "${PROGKEY}" "" "nisaba"
  !insertmacro ${action} "${PROGKEY}\DefaultIcon" "" '"$INSTDIR\nisaba.exe",0'
  !insertmacro ${action} "${PROGKEY}\Application" "ApplicationName" "nisaba"
  !insertmacro ${action} "${PROGKEY}\shell\open" "MultiSelectModel" "Document"
  !insertmacro ${action} "${PROGKEY}\shell\open\command" "" '"$INSTDIR\nisaba.exe" "%1"'
  !insertmacro ${action} "${CAPABILITIES}" "ApplicationName" "nisaba"
  !insertmacro ${action} "${CAPABILITIES}" "ApplicationIcon" '"$INSTDIR\nisaba.exe",0'
  !insertmacro ${action} "${CAPABILITIES}" "ApplicationDescription" "nisaba (Text, CSV, TSV, Markdown, JSON)"
  !insertmacro Extension ${action} txt
  !insertmacro Extension ${action} log
  !insertmacro Extension ${action} md
  !insertmacro Extension ${action} markdown
  !insertmacro Extension ${action} csv
  !insertmacro Extension ${action} tsv
  !insertmacro Extension ${action} json
  !insertmacro Extension ${action} jsonc
  !insertmacro Extension ${action} jsonl
  !insertmacro Extension ${action} ndjson
  !insertmacro ${action} "${REGISTERED}" "nisaba" "${CAPABILITIES}"
!macroend

; ReadRegStr alone cannot distinguish a missing value from REG_NONE, which
; is also valid under OpenWithProgids. Only manage our exact REG_SZ values.
!macro InspectAssociation key name
  System::Call 'advapi32::RegGetValueW(p ${HKCU}, w "${key}", w "${name}", i 0x1000ffff, *i .r1, p 0, p 0) i.r0'
!macroend

!macro CheckAssociation key name value
  !insertmacro InspectAssociation "${key}" "${name}"
  ${If} $0 == 0
    ${If} $1 != 1
    ${OrIf} $2 != "$INSTDIR\nisaba.exe"
      Goto collision
    ${EndIf}
    ClearErrors
    ReadRegStr $3 HKCU "${key}" "${name}"
    IfErrors collision
    StrCmp $3 `${value}` +2
      Goto collision
  ${ElseIf} $0 != 2 ; ERROR_FILE_NOT_FOUND
    Goto collision
  ${EndIf}
!macroend

!macro CheckAssociations
  ; Explorer interprets percent placeholders even inside quotes.
  ${StrStr} $0 "$INSTDIR" "%"
  StrCmp $0 "" +2
    Goto collision
  ; Do not shadow a machine-wide handler in the native Explorer view.
  SetRegView 64
  ${IfNot} HKLM ${RegKeyIsEmpty} "${PROGKEY}"
    Goto collision
  ${EndIf}
  ClearErrors
  ReadRegStr $0 HKLM "${REGISTERED}" "nisaba"
  IfErrors +2
    Goto collision
  SetRegView 32
  ReadRegStr $2 HKCU "${KEY}" "AssociationOwner"
  ${If} $2 == ""
    ${IfNot} HKCU ${RegKeyIsEmpty} "${PROGKEY}"
      Goto collision
    ${EndIf}
    ${IfNot} HKCU ${RegKeyIsEmpty} "${CAPABILITIES}"
      Goto collision
    ${EndIf}
  ${ElseIf} $2 != "$INSTDIR\nisaba.exe"
    Goto collision
  ${EndIf}
  !insertmacro Associations CheckAssociation
!macroend

; Existing entries already match. Journal only newly added values, including
; those repaired by an upgrade. The key (never the value name) ends the stack.
!macro AddAssociation key name value
  ClearErrors
  ReadRegStr $0 HKCU "${key}" "${name}"
  ${If} ${Errors}
    ClearErrors
    WriteRegStr HKCU "${key}" "${name}" `${value}`
    IfErrors registry_failed
    Push ""
    Push "Absent"
    Push "${name}"
    Push "${key}"
  ${EndIf}
!macroend

!macro RemoveAssociation key name value
  !insertmacro InspectAssociation "${key}" "${name}"
  ${If} $0 == 0
    ${If} $1 == 1
      ClearErrors
      ReadRegStr $3 HKCU "${key}" "${name}"
      IfErrors locked
      ${If} $3 == `${value}`
        DeleteRegValue HKCU "${key}" "${name}"
        IfErrors locked
      ${EndIf}
    ${EndIf}
  ${ElseIf} $0 != 2 ; Missing values are expected on a retry.
    Goto locked
  ${EndIf}
!macroend

!macro Prune key
  ${If} HKCU ${RegKeyIsEmpty} "${key}"
    DeleteRegKey /ifempty HKCU "${key}"
  ${EndIf}
!macroend

!macro PruneAssociations
  !insertmacro Prune "${PROGKEY}\shell\open\command"
  !insertmacro Prune "${PROGKEY}\shell\open"
  !insertmacro Prune "${PROGKEY}\shell"
  !insertmacro Prune "${PROGKEY}\DefaultIcon"
  !insertmacro Prune "${PROGKEY}\Application"
  !insertmacro Prune "${PROGKEY}"
  !insertmacro Prune "${CAPABILITIES}\FileAssociations"
  !insertmacro Prune "${CAPABILITIES}"
!macroend

!macro NotifyAssociations
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
