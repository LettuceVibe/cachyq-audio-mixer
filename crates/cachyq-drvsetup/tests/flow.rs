//! The install and uninstall decisions of `cachyq-drvsetup`, run against a
//! fake machine that records every call, so the order of removals and the
//! "one root node, one package" rules are checked on any platform. The
//! SetupAPI half only runs on Windows (WIN-20 in the VM).

use cachyq_drvsetup::*;

const ROOT: &str = "ROOT\\MEDIA\\0000";
const OWN_INF: &str = "cachyqvad.inf";

#[derive(Default)]
struct Fake {
    nodes: Vec<Node>,
    packages: Vec<Package>,
    bound: Option<String>,
    service: bool,
    calls: Vec<String>,
    next_oem: u32,
    /// The package a "new version" install brings; the same text installs nothing new.
    installed_version: String,
    offered_version: String,
    reboot_on_remove: bool,
    fail_remove: Option<String>,
    install_binds_nothing: bool,
}

fn root_node() -> Node {
    Node { instance_id: ROOT.into(), hardware_ids: vec!["Root\\cachyqvad".into()], present: true }
}
fn child(key: &str, present: bool) -> Node {
    Node {
        instance_id: format!("CACHYQVAD\\ENDPOINT\\{key}"),
        hardware_ids: vec!["cachyqvad\\Endpoint".into()],
        present,
    }
}
fn pkg(oem: &str, original: &str) -> Package {
    Package { oem_name: oem.into(), original_name: original.into() }
}

impl Fake {
    fn new() -> Self {
        Fake { next_oem: 10, installed_version: String::new(), offered_version: "1".into(), ..Default::default() }
    }
    fn with_install(mut self, version: &str) -> Self {
        let oem = format!("oem{}.inf", self.next_oem);
        self.next_oem += 1;
        self.packages.push(pkg(&oem, OWN_INF));
        self.bound = Some(oem);
        self.installed_version = version.into();
        self.nodes.push(root_node());
        self
    }
    fn position(&self, what: &str) -> usize {
        self.calls.iter().position(|c| c == what).unwrap_or_else(|| panic!("no call {what}: {:?}", self.calls))
    }
}

impl Backend for Fake {
    fn nodes(&mut self) -> Result<Vec<Node>, String> { Ok(self.nodes.clone()) }
    fn create_root(&mut self) -> Result<(), String> {
        self.calls.push("create_root".into());
        self.nodes.push(root_node());
        Ok(())
    }
    fn install_driver(&mut self, inf: &str, new_root: bool) -> Result<bool, String> {
        self.calls.push(format!("install {inf} new_root={new_root}"));
        if self.install_binds_nothing { return Ok(false); }
        if new_root || self.installed_version != self.offered_version {
            let oem = format!("oem{}.inf", self.next_oem);
            self.next_oem += 1;
            self.packages.push(pkg(&oem, OWN_INF));
            self.bound = Some(oem);
            self.installed_version = self.offered_version.clone();
        }
        Ok(false)
    }
    fn bound_package(&mut self, instance_id: &str) -> Result<Option<String>, String> {
        assert_eq!(instance_id, ROOT);
        Ok(self.bound.clone())
    }
    fn packages(&mut self) -> Result<Vec<Package>, String> { Ok(self.packages.clone()) }
    fn remove_node(&mut self, instance_id: &str) -> Result<bool, String> {
        self.calls.push(format!("remove_node {instance_id}"));
        if self.fail_remove.as_deref() == Some(instance_id) { return Err("access denied".into()); }
        self.nodes.retain(|n| n.instance_id != instance_id);
        Ok(self.reboot_on_remove && instance_id == ROOT)
    }
    fn uninstall_package(&mut self, oem: &str, force: bool) -> Result<bool, String> {
        self.calls.push(format!("uninstall_package {oem} force={force}"));
        self.packages.retain(|p| p.oem_name != oem);
        if self.bound.as_deref() == Some(oem) { self.bound = None; }
        Ok(false)
    }
    fn service_present(&mut self) -> Result<bool, String> { Ok(self.service) }
    fn delete_service(&mut self) -> Result<bool, String> {
        self.calls.push("delete_service".into());
        self.service = false;
        Ok(false)
    }
}

fn roots(f: &mut Fake) -> usize { f.nodes().unwrap().iter().filter(|n| is_root_node(n)).count() }

#[test]
fn fresh_install_makes_one_root_and_one_package() {
    let mut f = Fake::new();
    let r = install(&mut f, "driver\\cachyqvad.inf");
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(f.calls, vec!["create_root", "install driver\\cachyqvad.inf new_root=true"]);
    assert_eq!(roots(&mut f), 1);
    assert_eq!(f.packages.len(), 1);
    assert_eq!(r.exit_code(), 0);
}

#[test]
fn install_over_an_existing_root_updates_it_and_creates_nothing() {
    let mut f = Fake::new().with_install("1");
    f.offered_version = "2".into();
    let r = install(&mut f, "x.inf");
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert!(!f.calls.iter().any(|c| c == "create_root"), "{:?}", f.calls);
    assert_eq!(roots(&mut f), 1);
    // The old package is gone and only the new one, the one the node uses, stays.
    assert_eq!(f.packages.len(), 1);
    assert_eq!(Some(f.packages[0].oem_name.clone()), f.bound);
    assert!(f.calls.contains(&"uninstall_package oem10.inf force=false".to_string()), "{:?}", f.calls);
}

#[test]
fn installing_the_same_version_again_changes_nothing() {
    let mut f = Fake::new().with_install("1");
    let r = install(&mut f, "x.inf");
    assert!(r.errors.is_empty());
    assert_eq!(f.packages.len(), 1);
    assert!(!f.calls.iter().any(|c| c.starts_with("uninstall_package")), "{:?}", f.calls);
}

#[test]
fn packages_of_other_programs_are_never_touched() {
    let mut f = Fake::new().with_install("1");
    f.packages.push(pkg("oem3.inf", "realtek.inf"));
    f.offered_version = "2".into();
    install(&mut f, "x.inf");
    assert!(f.packages.iter().any(|p| p.oem_name == "oem3.inf"));
}

#[test]
fn two_root_nodes_are_refused_and_nothing_is_changed() {
    let mut f = Fake::new().with_install("1");
    f.nodes.push(Node { instance_id: "ROOT\\MEDIA\\0001".into(), hardware_ids: vec!["ROOT\\CACHYQVAD".into()], present: true });
    let r = install(&mut f, "x.inf");
    assert_eq!(r.exit_code(), 1);
    assert!(r.errors[0].contains("2 root"), "{:?}", r.errors);
    assert!(f.calls.is_empty(), "{:?}", f.calls);
}

#[test]
fn an_install_that_leaves_the_root_without_a_driver_fails() {
    let mut f = Fake::new();
    f.install_binds_nothing = true;
    let r = install(&mut f, "x.inf");
    assert_eq!(r.exit_code(), 1);
}

#[test]
fn uninstall_removes_children_then_roots_then_packages_then_the_service() {
    let mut f = Fake::new().with_install("1");
    f.nodes.push(child("cachyq.strip.1", true));
    f.nodes.push(child("cachyq.bus.b1", false)); // present or not
    f.service = true;
    let r = uninstall(&mut f);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let last_child = f.position("remove_node CACHYQVAD\\ENDPOINT\\cachyq.bus.b1")
        .max(f.position("remove_node CACHYQVAD\\ENDPOINT\\cachyq.strip.1"));
    let root = f.position(&format!("remove_node {ROOT}"));
    let package = f.position("uninstall_package oem10.inf force=true");
    let service = f.position("delete_service");
    assert!(last_child < root && root < package && package < service, "{:?}", f.calls);
    assert!(f.nodes.is_empty() && f.packages.is_empty() && !f.service);
    assert_eq!(r.exit_code(), 0);
}

#[test]
fn uninstall_on_a_clean_machine_does_nothing_and_succeeds() {
    let mut f = Fake::new();
    let r = uninstall(&mut f);
    assert_eq!(r.exit_code(), 0);
    assert!(f.calls.is_empty());
}

#[test]
fn a_pending_reboot_is_reported_not_called_success() {
    let mut f = Fake::new().with_install("1");
    f.reboot_on_remove = true;
    let r = uninstall(&mut f);
    assert!(r.errors.is_empty());
    assert!(r.reboot_pending);
    assert_eq!(r.exit_code(), 3010);
    // The rest still ran.
    assert!(f.packages.is_empty());
}

#[test]
fn a_failed_removal_is_reported_and_the_rest_still_runs() {
    let mut f = Fake::new().with_install("1");
    f.nodes.push(child("cachyq.strip.1", true));
    f.fail_remove = Some("CACHYQVAD\\ENDPOINT\\cachyq.strip.1".into());
    let r = uninstall(&mut f);
    assert_eq!(r.exit_code(), 1);
    assert!(r.errors.iter().any(|e| e.contains("strip.1") && e.contains("access denied")), "{:?}", r.errors);
    assert!(f.packages.is_empty(), "the package is still removed");
    // An error outranks a pending reboot.
    let mut g = Fake::new().with_install("1");
    g.reboot_on_remove = true;
    g.nodes.push(child("k", true));
    g.fail_remove = Some("CACHYQVAD\\ENDPOINT\\k".into());
    assert_eq!(uninstall(&mut g).exit_code(), 1);
}

#[test]
fn status_counts_every_node_present_or_not() {
    let mut f = Fake::new().with_install("1");
    f.nodes.push(child("a", true));
    f.nodes.push(child("b", false));
    f.service = true;
    let s = status(&mut f).unwrap();
    assert_eq!(s.root_nodes, 1);
    assert_eq!(s.child_nodes, 2);
    assert_eq!(s.packages, 1);
    assert!(s.service);
    assert!(!s.is_clean());
    assert!(status(&mut Fake::new()).unwrap().is_clean());
}

#[test]
fn nodes_match_by_hardware_id_in_any_case_or_by_instance_path() {
    let mk = |id: &str, hw: &[&str]| Node { instance_id: id.into(), hardware_ids: hw.iter().map(|s| s.to_string()).collect(), present: true };
    assert!(is_root_node(&mk("ROOT\\MEDIA\\0000", &["ROOT\\CACHYQVAD"])));
    assert!(!is_root_node(&mk("ROOT\\MEDIA\\0000", &["Root\\other"])));
    assert!(is_child_node(&mk("CACHYQVAD\\ENDPOINT\\k", &[])));
    assert!(is_child_node(&mk("X\\Y\\Z", &["CACHYQVAD\\ENDPOINT"])));
    assert!(!is_child_node(&mk("ROOT\\MEDIA\\0000", &["Root\\cachyqvad"])));
}

#[test]
fn arguments_and_exit_codes() {
    let a = |v: &[&str]| parse_args(v.iter().map(|s| s.to_string()));
    assert_eq!(a(&["install", "driver\\cachyqvad.inf"]), Ok(Command::Install("driver\\cachyqvad.inf".into())));
    assert_eq!(a(&["uninstall"]), Ok(Command::Uninstall));
    assert_eq!(a(&["status"]), Ok(Command::Status));
    assert!(a(&[]).is_err());
    assert!(a(&["install"]).is_err());
    assert!(a(&["frobnicate"]).is_err());
    assert!(a(&["uninstall", "extra"]).is_err());
}
