; Hooks for Tauri's NSIS template (chapter 70 §5.1). Tauri copies the files
; of the install folder, writes the uninstall entry and the shortcut; these
; hooks add what the template does not do, or does differently:
;
;   * refuse anything older than Windows 11;
;   * wait for a running app to be quit, never kill it (the template would
;     offer to kill it: the hook runs first, so by then nothing is running);
;   * install the driver package and its one root node (cachyq-drvsetup);
;   * name the Start menu shortcut CachyQ;
;   * on uninstall: remove the driver's nodes and package first, then the
;     Run value, and the user's settings if asked.
;
; The names below are the spec's values for {{APP}} and {{APP_NAME}}.

!define CQ_APP "cachyq-audio-mixer"
!define CQ_SHORTCUT "CachyQ"
!define CQ_SETUP_EXE "$INSTDIR\cachyq-drvsetup.exe"

; Windows 11 is build 22000. The registry's build number is not subject to
; the compatibility shims a version call can be under.
!macro CQ_CheckWindows11
  ReadRegStr $0 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion" "CurrentBuildNumber"
  ${If} $0 < 22000
    MessageBox MB_OK|MB_ICONSTOP "CachyQ Virtual Audio Mixer needs Windows 11." /SD IDOK
    Abort "CachyQ Virtual Audio Mixer needs Windows 11."
  ${EndIf}
!macroend

; Waits until no cachyq-audio-mixer.exe runs in any session. Asks the user
; to quit it from the tray; Cancel stops the setup. Silent runs wait up to
; two minutes and then stop. Never ends a process.
!macro CQ_WaitDef PFX TAG
  Function ${PFX}CQ_WaitForQuit
    Push $0
    Push $1
    StrCpy $1 0
    cq_check_${TAG}:
    nsExec::Exec '"$SYSDIR\cmd.exe" /c "tasklist /fi $\"IMAGENAME eq ${CQ_APP}.exe$\" /nh | find /i $\"${CQ_APP}.exe$\""'
    Pop $0
    ; find exits 0 when it saw the name: the app is running.
    IntCmp $0 0 cq_running_${TAG} cq_done_${TAG} cq_done_${TAG}
    cq_running_${TAG}:
    IfSilent cq_silent_${TAG} 0
    MessageBox MB_RETRYCANCEL|MB_ICONINFORMATION "CachyQ is running. Quit it from its tray icon (right-click, Quit), then click Retry." IDRETRY cq_check_${TAG}
    Abort "CachyQ is still running."
    cq_silent_${TAG}:
    IntOp $1 $1 + 1
    IntCmp $1 120 cq_giveup_${TAG} 0 cq_giveup_${TAG}
    Sleep 1000
    Goto cq_check_${TAG}
    cq_giveup_${TAG}:
    Abort "CachyQ is still running."
    cq_done_${TAG}:
    Pop $1
    Pop $0
  FunctionEnd
!macroend
!insertmacro CQ_WaitDef "" inst
!insertmacro CQ_WaitDef "un." uninst

!macro NSIS_HOOK_PREINSTALL
  !insertmacro CQ_CheckWindows11
  Call CQ_WaitForQuit
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; The driver package and the root node. Exit code 3010 means done, with a
  ; restart due; anything else but 0 is a failure.
  DetailPrint "Installing the audio driver"
  nsExec::ExecToLog '"${CQ_SETUP_EXE}" install "$INSTDIR\driver\cachyqvad.inf"'
  Pop $0
  IntCmp $0 0 cq_drv_ok 0 0
  IntCmp $0 3010 cq_drv_reboot 0 0
  MessageBox MB_OK|MB_ICONSTOP "The audio driver could not be installed (code $0). The setup log has the details." /SD IDOK
  Abort "The audio driver could not be installed."
  cq_drv_reboot:
  SetRebootFlag true
  cq_drv_ok:

  ; The shortcut is named CachyQ. Renaming the template's keeps what it
  ; carries (the app's identity for notifications).
  Delete "$SMPROGRAMS\${CQ_SHORTCUT}.lnk"
  Rename "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$SMPROGRAMS\${CQ_SHORTCUT}.lnk"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  Call un.CQ_WaitForQuit
  ; Tauri's template reads the "delete application data" answer only from the
  ; uninstall page's checkbox, which a silent run skips. /DELETEAPPDATA gives
  ; the same answer from the command line.
  ${GetOptions} $CMDLINE "/DELETEAPPDATA" $0
  ${IfNot} ${Errors}
    StrCpy $DeleteAppDataCheckboxState 1
  ${EndIf}
  ; An upgrade runs this uninstaller too; the new install updates the driver
  ; itself, so only a real uninstall removes it here.
  ${If} $UpdateMode <> 1
    DetailPrint "Removing the audio driver"
    nsExec::ExecToLog '"${CQ_SETUP_EXE}" uninstall'
    Pop $0
    ${If} $0 = 3010
      SetRebootFlag true
    ${ElseIf} $0 <> 0
      MessageBox MB_OK|MB_ICONEXCLAMATION "Some parts of the audio driver could not be removed (code $0). The rest is removed." /SD IDOK
    ${EndIf}
    Delete "$SMPROGRAMS\${CQ_SHORTCUT}.lnk"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    ; The current user's autostart value (the template deletes one named after the product).
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${CQ_APP}"
    ; The settings and logs, when the user ticked the box on the uninstall page.
    ${If} $DeleteAppDataCheckboxState = 1
      SetShellVarContext current
      RmDir /r "$APPDATA\${CQ_APP}"
      RmDir /r "$LOCALAPPDATA\${CQ_APP}"
    ${EndIf}
  ${EndIf}
!macroend
