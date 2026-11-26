; The installer's driver step (chapter 70 §5.1, step 5), in a file of its own so
; that test-driver-step.sh can run it in a small installer with a stand-in
; for cachyq-drvsetup.exe.
;
; What it does with the helper's answer:
;   0     done;
;   3010  done, a restart is due (SetRebootFlag);
;   other, or nsExec could not run the helper ("error", "timeout"):
;         the driver step failed. The installer fails visibly: a stop dialog in
;         a normal run, and in a silent run (/S) the exit code 3 with the
;         reason in the log. The app files already copied stay where they are;
;         the uninstall entry is there, so the user can run the uninstaller or
;         the installer again. The shortcuts Tauri's template made (named
;         after the product; LNK1 and LNK2) are deleted: no shortcut to an
;         app without its driver (spec 70 §5.1, owner decision 2026-11-26).
;
; nsExec returns the text "error" when it could not start the program; a
; numeric comparison would read that as 0, so the text is checked first.

!include "LogicLib.nsh"

!macro CQ_DriverInstall EXE INF LNK1 LNK2
  DetailPrint "Installing the audio driver"
  nsExec::ExecToLog '"${EXE}" install "${INF}"'
  Pop $0
  ${If} $0 == "error"
  ${OrIf} $0 == "timeout"
    StrCpy $0 "could not be started"
  ${ElseIf} $0 = 0
    StrCpy $0 "ok"
  ${ElseIf} $0 = 3010
    SetRebootFlag true
    StrCpy $0 "ok"
  ${Else}
    StrCpy $0 "failed with code $0"
  ${EndIf}
  ${If} $0 != "ok"
    DetailPrint "The audio driver $0."
    ; Tauri's template made its shortcuts before this hook ran (installer.nsi
    ; of tauri-bundler 2.10.6: CreateOrUpdateStartMenuShortcut, then
    ; NSIS_HOOK_POSTINSTALL). An app without its driver only fails to start,
    ; so they go (spec 70 §5.1: no shortcut when the driver step fails).
    Delete "${LNK1}"
    Delete "${LNK2}"
    MessageBox MB_OK|MB_ICONSTOP "The audio driver could not be installed (it $0).$\r$\n$\r$\nCachyQ is not working. The setup log has the details; run the installer again, or uninstall CachyQ." /SD IDOK
    SetErrorLevel 3
    Abort "The audio driver could not be installed."
  ${EndIf}
!macroend
