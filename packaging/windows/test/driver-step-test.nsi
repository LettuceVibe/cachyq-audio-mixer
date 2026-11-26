; A small installer that runs the driver step against a stand-in helper.
; Built and run by ../test-driver-step.sh.
Unicode true
OutFile "${OUT}"
InstallDir "$TEMP\cachyq-driver-step-test"
RequestExecutionLevel user
SilentInstall silent
!include "${__FILEDIR__}\..\installer-driver-step.nsh"
Section
  FileOpen $1 "$EXEDIR\shortcut1.lnk" w
  FileClose $1
  FileOpen $1 "$EXEDIR\shortcut2.lnk" w
  FileClose $1
  !insertmacro CQ_DriverInstall "$EXEDIR\${STUB}" "x.inf" "$EXEDIR\shortcut1.lnk" "$EXEDIR\shortcut2.lnk"
  ; Reached only when the step passed.
  FileOpen $1 "$EXEDIR\reached.txt" w
  FileClose $1
  IfRebootFlag 0 +3
    FileOpen $1 "$EXEDIR\reboot.txt" w
    FileClose $1
SectionEnd
