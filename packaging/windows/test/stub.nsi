; Stands in for cachyq-drvsetup.exe: ends with the exit code CODE.
Unicode true
OutFile "${OUT}"
RequestExecutionLevel user
SilentInstall silent
Section
  SetErrorLevel ${CODE}
SectionEnd
