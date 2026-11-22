//! Installing and removing the virtual audio driver (spec 70 §5.1).
//!
//! The decisions live here and run on any platform; they talk to the machine
//! through [`Backend`]. The Windows backend (`win.rs`) is the only part that
//! calls SetupAPI, so the rules below are tested against a fake machine.
//!
//! The rules:
//! * there is exactly one root node, `Root\cachyqvad`. Install updates the
//!   one that exists and creates one only when there is none; if it finds
//!   several it changes nothing, because the driver refuses a second root;
//! * after an install exactly one package of ours stays in the driver store,
//!   the one the root node uses;
//! * uninstall removes every child node (present or not), then the root
//!   node, then every package of ours, then the driver's service entry,
//!   and keeps going past a failure so as little as possible is left;
//! * a removal Windows defers to the next restart is reported as such, never
//!   as plain success.

#[cfg(windows)]
pub mod win;

/// Hardware id of the one root node.
pub const ROOT_HARDWARE_ID: &str = "Root\\cachyqvad";
/// Hardware id of an endpoint's child node; its instance path starts the same way.
pub const CHILD_HARDWARE_ID: &str = "cachyqvad\\Endpoint";
/// The file name the package was built from; names our packages in the store.
pub const PACKAGE_INF_NAME: &str = "cachyqvad.inf";
/// The driver's service name, and so its key under `Services`.
pub const SERVICE_NAME: &str = "cachyqvad";
/// What the helper exits with when the work is done but a restart is still due.
pub const EXIT_REBOOT_PENDING: i32 = 3010;

/// A device node of ours as the machine lists it, present or not.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub instance_id: String,
    pub hardware_ids: Vec<String>,
    pub present: bool,
}

/// A package in the driver store: its store name (`oem12.inf`) and the file
/// name it was built from.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub oem_name: String,
    pub original_name: String,
}

fn has_id(node: &Node, id: &str) -> bool {
    node.hardware_ids.iter().any(|h| h.eq_ignore_ascii_case(id))
}

pub fn is_root_node(node: &Node) -> bool {
    has_id(node, ROOT_HARDWARE_ID)
}

pub fn is_child_node(node: &Node) -> bool {
    let prefix = format!("{CHILD_HARDWARE_ID}\\");
    has_id(node, CHILD_HARDWARE_ID)
        || node.instance_id.len() >= prefix.len()
            && node.instance_id[..prefix.len()].eq_ignore_ascii_case(&prefix)
}

fn is_our_package(p: &Package) -> bool {
    p.original_name.eq_ignore_ascii_case(PACKAGE_INF_NAME)
}

/// What the helper needs from the machine. Every method that can leave work
/// for the next restart returns whether it did.
pub trait Backend {
    /// Every device node of ours, present or not: the root node(s) and the children.
    fn nodes(&mut self) -> Result<Vec<Node>, String>;
    /// Registers the root node with no driver yet.
    fn create_root(&mut self) -> Result<(), String>;
    /// Puts the package in the driver store and gives it to the root node.
    /// `new_root` is true for a node just created, which has no driver to compare with.
    fn install_driver(&mut self, inf: &str, new_root: bool) -> Result<bool, String>;
    /// The store name of the package a node uses.
    fn bound_package(&mut self, instance_id: &str) -> Result<Option<String>, String>;
    /// Every package in the store, with its original file name.
    fn packages(&mut self) -> Result<Vec<Package>, String>;
    fn remove_node(&mut self, instance_id: &str) -> Result<bool, String>;
    /// `force` deletes even a package a device still lists, for uninstall.
    fn uninstall_package(&mut self, oem_name: &str, force: bool) -> Result<bool, String>;
    fn service_present(&mut self) -> Result<bool, String>;
    fn delete_service(&mut self) -> Result<bool, String>;
}

/// What a run did and how it went.
#[derive(Debug, Default)]
pub struct Report {
    pub actions: Vec<String>,
    pub errors: Vec<String>,
    pub reboot_pending: bool,
}

impl Report {
    /// 0 done, 1 failed (outranks a restart), 3010 done but a restart is due.
    pub fn exit_code(&self) -> i32 {
        if !self.errors.is_empty() {
            1
        } else if self.reboot_pending {
            EXIT_REBOOT_PENDING
        } else {
            0
        }
    }

    pub fn print(&self) {
        for a in &self.actions {
            println!("{a}");
        }
        for e in &self.errors {
            eprintln!("error: {e}");
        }
        if self.reboot_pending {
            println!("a restart is needed to finish (Windows deferred a removal)");
        }
    }

    fn note(&mut self, text: impl Into<String>) {
        self.actions.push(text.into());
    }
    fn fail(&mut self, text: impl Into<String>) {
        self.errors.push(text.into());
    }
    /// Notes the outcome of one step: success (maybe deferring), or an error.
    fn step(&mut self, what: String, result: Result<bool, String>) {
        match result {
            Ok(reboot) => {
                self.reboot_pending |= reboot;
                self.note(what);
            }
            Err(e) => self.fail(format!("{what} failed: {e}")),
        }
    }
}

/// Installs the package, or updates the installed one, and leaves exactly
/// one package of ours in the store.
pub fn install(b: &mut dyn Backend, inf: &str) -> Report {
    let mut r = Report::default();
    let nodes = match b.nodes() {
        Ok(n) => n,
        Err(e) => {
            r.fail(format!("cannot list device nodes: {e}"));
            return r;
        }
    };
    let root_count = nodes.iter().filter(|n| is_root_node(n)).count();
    if root_count > 1 {
        r.fail(format!(
            "found {root_count} root nodes for the driver; there must be one, and the driver refuses a second. \
             Run uninstall, then install again."
        ));
        return r;
    }
    let new_root = root_count == 0;
    if new_root {
        if let Err(e) = b.create_root() {
            r.fail(format!("cannot create the root device node: {e}"));
            return r;
        }
        r.note("created the root device node");
    }
    match b.install_driver(inf, new_root) {
        Ok(reboot) => {
            r.reboot_pending |= reboot;
            r.note(format!("installed {inf}"));
        }
        Err(e) => {
            r.fail(format!("cannot install {inf}: {e}"));
            return r;
        }
    }

    // The root node must now exist once and use a package of ours.
    let root = match b.nodes() {
        Ok(n) => n.into_iter().find(is_root_node),
        Err(e) => {
            r.fail(format!("cannot list device nodes: {e}"));
            return r;
        }
    };
    let Some(root) = root else {
        r.fail("the root device node is not there after the install");
        return r;
    };
    let keep = match b.bound_package(&root.instance_id) {
        Ok(Some(p)) => p,
        Ok(None) => {
            r.fail("the root device node has no driver after the install");
            return r;
        }
        Err(e) => {
            r.fail(format!("cannot read the root node's driver: {e}"));
            return r;
        }
    };

    // Only the package the node uses stays.
    match b.packages() {
        Ok(all) => {
            for p in all.iter().filter(|p| is_our_package(p) && !p.oem_name.eq_ignore_ascii_case(&keep)) {
                let res = b.uninstall_package(&p.oem_name, false);
                r.step(format!("removed the older package {}", p.oem_name), res);
            }
        }
        Err(e) => r.fail(format!("cannot list the driver store: {e}")),
    }
    r
}

/// Removes everything the install made, in the order of spec 70 §5.1.
pub fn uninstall(b: &mut dyn Backend) -> Report {
    let mut r = Report::default();
    match b.nodes() {
        Ok(nodes) => {
            // Children first, then the root: a child needs its parent's driver to be removed.
            let order = nodes.iter().filter(|n| is_child_node(n)).chain(nodes.iter().filter(|n| is_root_node(n)));
            for n in order {
                let state = if n.present { "" } else { " (not present)" };
                let res = b.remove_node(&n.instance_id);
                r.step(format!("removed node {}{state}", n.instance_id), res);
            }
        }
        Err(e) => r.fail(format!("cannot list device nodes: {e}")),
    }
    match b.packages() {
        Ok(all) => {
            for p in all.iter().filter(|p| is_our_package(p)) {
                let res = b.uninstall_package(&p.oem_name, true);
                r.step(format!("removed package {}", p.oem_name), res);
            }
        }
        Err(e) => r.fail(format!("cannot list the driver store: {e}")),
    }
    match b.service_present() {
        Ok(true) => {
            let res = b.delete_service();
            r.step(format!("deleted the {SERVICE_NAME} service"), res);
        }
        Ok(false) => {}
        Err(e) => r.fail(format!("cannot look for the {SERVICE_NAME} service: {e}")),
    }
    r
}

/// What is installed now, for the installer's checks and WIN-20.
#[derive(Debug, PartialEq)]
pub struct Status {
    pub root_nodes: usize,
    pub child_nodes: usize,
    pub packages: usize,
    pub service: bool,
}

impl Status {
    pub fn is_clean(&self) -> bool {
        self.root_nodes == 0 && self.child_nodes == 0 && self.packages == 0 && !self.service
    }
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "root nodes: {}", self.root_nodes)?;
        writeln!(f, "child nodes (present or not): {}", self.child_nodes)?;
        writeln!(f, "packages in the driver store: {}", self.packages)?;
        write!(f, "service entry: {}", if self.service { "yes" } else { "no" })
    }
}

pub fn status(b: &mut dyn Backend) -> Result<Status, String> {
    let nodes = b.nodes()?;
    Ok(Status {
        root_nodes: nodes.iter().filter(|n| is_root_node(n)).count(),
        child_nodes: nodes.iter().filter(|n| is_child_node(n)).count(),
        packages: b.packages()?.iter().filter(|p| is_our_package(p)).count(),
        service: b.service_present()?,
    })
}

#[derive(Debug, PartialEq)]
pub enum Command {
    Install(String),
    Uninstall,
    Status,
}

pub const USAGE: &str = "usage: cachyq-drvsetup install <path to cachyqvad.inf> | uninstall | status\n\
exit codes: 0 done, 1 failed, 2 bad arguments, 3010 done but a restart is due";

pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Command, String> {
    let v: Vec<String> = args.into_iter().collect();
    match v.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["install", inf] => Ok(Command::Install((*inf).to_string())),
        ["uninstall"] => Ok(Command::Uninstall),
        ["status"] => Ok(Command::Status),
        _ => Err(USAGE.to_string()),
    }
}
