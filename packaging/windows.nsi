; Archive that extracts itself to C:\tricore_toolchain. build-win.sh runs this
; in the directory that holds "root", the tree to pack, and defines OUTFILE.
;
; It asks only for the folder. /S extracts without a window, and /D=C:\other,
; given last, changes the folder. It writes no registry keys and no PATH.
;
; Requirements: None
; Plans: 35@plans/20270101_014653_deb-and-windows-packages.md

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
CRCCheck force

Name "TriCore toolchain"
OutFile "${OUTFILE}"
InstallDir "C:\tricore_toolchain"
; A normal user may create a folder in C:\, so there is no administrator prompt.
RequestExecutionLevel user
AllowSkipFiles off
ShowInstDetails show

Page directory
Page instfiles

Section
    SetOutPath "$INSTDIR"
    File /r "root\*"
SectionEnd
