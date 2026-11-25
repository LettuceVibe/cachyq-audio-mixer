//! The helper's command line and exit codes (chapter 70 §2.7). Shared by
//! nothing: the engine writes the same words in `native::helper_policy`.

#![cfg_attr(not(windows), allow(dead_code))]

/// The command line's request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Detection (chapter 70 §2.8): the harmless read through the interface.
    Probe,
    /// Makes `id` the default render endpoint for each role.
    Set { id: String, roles: Vec<Role> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Console,
    Multimedia,
    Communications,
}

/// The call was made and worked.
pub const DONE: i32 = 0;
/// The call was made and returned an error.
pub const FAILED: i32 = 1;
/// The interface (or a default endpoint to try it on) is not there.
pub const NOT_THERE: i32 = 2;
/// Not Windows.
#[cfg_attr(windows, allow(dead_code))]
pub const UNSUPPORTED: i32 = 3;
/// The command line is wrong.
pub const USAGE: i32 = 64;

/// A test fault for WIN-13, from `CACHYQ_POLICY_FAULT`: applied at a set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// An access violation.
    Crash,
    /// Never ends (the engine kills it after 2 s).
    Hang,
}

pub const FAULT_VAR: &str = "CACHYQ_POLICY_FAULT";

impl Fault {
    pub fn from_env(value: Option<&str>) -> Option<Fault> {
        match value? {
            "crash" => Some(Fault::Crash),
            "hang" => Some(Fault::Hang),
            _ => None,
        }
    }
}

pub fn parse(args: &[String]) -> Result<Request, String> {
    match args.first().map(String::as_str) {
        Some("probe") if args.len() == 1 => Ok(Request::Probe),
        Some("set") => {
            let id = args.get(1).filter(|s| !s.is_empty()).ok_or("set: no endpoint id")?.clone();
            let roles = args[2..]
                .iter()
                .map(|r| match r.as_str() {
                    "console" => Ok(Role::Console),
                    "multimedia" => Ok(Role::Multimedia),
                    "communications" => Ok(Role::Communications),
                    other => Err(format!("set: unknown role {other:?}")),
                })
                .collect::<Result<Vec<_>, _>>()?;
            if roles.is_empty() {
                return Err("set: no role".into());
            }
            Ok(Request::Set { id, roles })
        }
        _ => Err("usage: probe | set <render endpoint id> <console|multimedia|communications>...".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn the_command_line_is_read() {
        assert_eq!(parse(&args(&["probe"])), Ok(Request::Probe));
        assert_eq!(
            parse(&args(&["set", "{0.0.0.00000000}.{x}", "console", "multimedia", "communications"])),
            Ok(Request::Set {
                id: "{0.0.0.00000000}.{x}".into(),
                roles: vec![Role::Console, Role::Multimedia, Role::Communications]
            })
        );
        assert!(parse(&args(&[])).is_err());
        assert!(parse(&args(&["probe", "x"])).is_err());
        assert!(parse(&args(&["set", "id"])).is_err());
        assert!(parse(&args(&["set", "", "console"])).is_err());
        assert!(parse(&args(&["set", "id", "loud"])).is_err());
    }

    #[test]
    fn the_test_faults_are_read() {
        assert_eq!(Fault::from_env(Some("crash")), Some(Fault::Crash));
        assert_eq!(Fault::from_env(Some("hang")), Some(Fault::Hang));
        assert_eq!(Fault::from_env(Some("")), None);
        assert_eq!(Fault::from_env(None), None);
    }
}
