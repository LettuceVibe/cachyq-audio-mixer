//! `cachyq-drvsetup`: installs, updates and removes the driver package and
//! its root device node. Run by the installer, elevated. Windows only.

#[cfg(not(windows))]
fn main() {
    eprintln!("cachyq-drvsetup installs a Windows driver and runs on Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    use cachyq_drvsetup::{install, parse_args, status, uninstall, win::SetupApi, Command};
    let cmd = match parse_args(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(usage) => {
            eprintln!("{usage}");
            std::process::exit(2);
        }
    };
    let mut machine = SetupApi::new();
    let code = match cmd {
        Command::Install(inf) => {
            let r = install(&mut machine, &inf);
            r.print();
            r.exit_code()
        }
        Command::Uninstall => {
            let r = uninstall(&mut machine);
            r.print();
            r.exit_code()
        }
        Command::Status => match status(&mut machine) {
            Ok(s) => {
                println!("{s}");
                0
            }
            Err(e) => {
                eprintln!("error: {e}");
                1
            }
        },
    };
    std::process::exit(code);
}
