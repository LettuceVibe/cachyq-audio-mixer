# Windows packaging

What is here, and how a build uses it. Everything runs in the Windows 11 test
VM; the checks marked "any machine" also run on Linux.

| File | What |
|---|---|
| `build-lsp-clap.sh` | builds LSP's CLAP bundle from its public source (MSYS2 MinGW-W64 shell, PHP on PATH); `make lsp-clap-windows` |
| `verify-clap-bundle.sh`, `test-lsp-clap.sh` | the bundle check (exports `clap_entry`, imports only Windows DLLs) and its tests, any machine; `make test-lsp-clap` |
| `handover.sh` | collects the installer, `cachyq-test.cer`, a release `cachyq-vadctl.exe`, a debug app (`cachyq-debug\`), the checklist and a README into `build/windows/handover/` for the real PC; `make handover-windows` (runs `make installer` first) |
| `installer-hooks.nsh` | what Tauri's NSIS installer does beyond its template (below) |
| `LSP-PLUGINS-SOURCE-OFFER.txt.in` | the written source offer, filled in by the build script |
| `../../src-tauri/tauri.installer.conf.json` | the bundle settings: product name, files of the install folder, hooks. Passed to `cargo tauri build` by `make installer` only: Tauri's build script checks every listed file whenever the app compiles, so it must not apply to plain builds. |

## The installer (chapter 70 §5.1)

`make installer` builds the driver package (`make driver`), the LSP bundle,
the takeover helper (`cachyq-audio-mixer-policy.exe`, its own crate `cachyq-policy-helper`) and `cachyq-drvsetup.exe`, then lets
Tauri's bundler make the NSIS installer. It needs `cargo install tauri-cli`
and `dist/` from `pnpm build`.

Tauri's template installs the files, the WebView2 bootstrapper (embedded),
the uninstall entry and the shortcut, per machine. The hooks add:

1. **Windows 11 only**: refuses a build number below 22000.
2. **Waits for the app to be quit**, never kills it. Tauri's own check would
   offer to kill; the hook runs first and holds until no
   `cachyq-audio-mixer.exe` runs in any session. Silent runs wait two minutes
   and stop.
3. **Driver** (`installer-driver-step.nsh`): `cachyq-drvsetup install` after the
   files are copied (exit 3010 sets the restart flag). Any other result, or a
   helper that cannot be started, fails the install visibly: a stop dialog, and
   in a silent run exit code 3 (`make test-driver-step` checks it, without
   installing a driver). The copied files stay; the uninstall entry exists. An upgrade is the same installer over the old
   one; the old uninstaller runs in update mode and leaves the driver alone,
   so `cachyq-drvsetup` updates it and keeps one package.
4. **Shortcut** renamed to `CachyQ`.
5. **Uninstall**: `cachyq-drvsetup uninstall` (children, root node, package,
   service entry) before the files go; the current user's Run value; the
   settings and logs when the "delete application data" box is ticked.

The driver package is signed with the test certificate only (§5.3). The
installer does not trust that certificate: a tester does that with
`certutil -f -addstore Root` and `TrustedPublisher` (as `driver/vm/package.cmd`
does on the build machine) and turns test signing on.
