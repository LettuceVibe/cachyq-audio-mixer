The application icon: the owner's neon palm (palm-neon pack, 2026-11-11), in
place of the placeholders written by build step B1 (chapter 60 §3.3).

- `palm/palm-neon-base.png`: the artwork as drawn, in its own pink. Never edited.
- `palm/NxN.png`: the artwork at each size, still pink. The shell recolours
  these at run time so the tray item's and the window's icon take the MAIN
  APP colour (`src/app_icon.rs`).
- `NxN.png`, `icon.png` (512 px): the installed icons, in the stock MAIN APP
  colour. The menu and the task bar read these; they do not follow a colour
  chosen later.

All of them are written by `python3 scripts/make-app-icons.py` (Pillow). Run
it again if the stock MAIN APP colour changes; a test in `src/app_icon.rs`
fails until you do. Keep the file names.
