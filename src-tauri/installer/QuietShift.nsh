; Legacy updaters can pass /D=<old per-user path>. Never put a privileged
; image there, even in silent mode. The gate pins this directory at build time.
!macro NSIS_HOOK_PREINSTALL
  ${If} "$PROGRAMFILES64" != "C:\Program Files"
    SetErrorLevel 41
    Abort
  ${EndIf}
  StrCpy $INSTDIR "$PROGRAMFILES64\WinDeck"
  SetOutPath "$INSTDIR"
  ClearErrors
  ${GetOptions} $CMDLINE "/WDTRANSFER" $R8
  ${IfNot} ${Errors}
    ; A migration cannot overwrite another installation.
    ${If} ${FileExists} "$INSTDIR\windeck.exe"
    ${OrIf} ${FileExists} "$INSTDIR\qs-bridge\*.*"
      SetErrorLevel 42
      Abort
    ${EndIf}
  ${EndIf}
  System::Call 'kernel32::GetFileAttributesW(w "$INSTDIR") i.r8'
  IntOp $8 $8 & 0x400
  ${If} $8 != 0
    SetErrorLevel 43
    Abort
  ${EndIf}
  ClearErrors
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; The bridge copied the signed self-contained setup into Program Files.
  ; Remove only that random transfer image, never a user's original download.
  ClearErrors
  ${GetOptions} $CMDLINE "/WDTRANSFER" $R8
  ${IfNot} ${Errors}
    StrCpy $R8 "$EXEFILE" 14
    ${If} "$EXEDIR" == "$PROGRAMFILES64"
    ${AndIf} $R8 == "WinDeck-Setup-"
      Delete /REBOOTOK "$EXEPATH"
    ${EndIf}
  ${EndIf}
  ClearErrors
!macroend
