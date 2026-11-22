//! Lists what a CLAP bundle offers: every plug-in's id, and every parameter
//! of the four the mixer uses, with its range and default.
//!
//!     cargo run -p cachyq-engine --features native --example clap_probe -- /full/path/lsp-plugins.clap

#[cfg(native_backend)]
fn main() {
    use cachyq_engine::native::clap::{plugin_id, Bundle};
    use cachyq_engine::native::graph::StageSlot;

    let path = std::env::args().nth(1).expect("the bundle's full path");
    let bundle = Bundle::open(std::path::Path::new(&path)).unwrap_or_else(|e| panic!("{e}"));
    let all = bundle.descriptors();
    println!("{} plug-ins", all.len());
    for d in &all {
        println!("  {}  {}  {}", d.id, d.name, d.version);
    }
    for slot in [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser, StageSlot::Limiter] {
        let id = plugin_id(slot);
        println!("\n{slot:?}: {id}");
        match bundle.inspect(id) {
            Ok(params) => {
                for p in params {
                    println!(
                        "  id {:>10}  flags {:#07x}  symbol {:<12} name {:<40} module {:<20} {} … {}  default {}",
                        p.id, p.flags, p.symbol, p.name, p.module, p.min, p.max, p.default
                    );
                }
            }
            Err(e) => println!("  {e}"),
        }
    }
}

#[cfg(not(native_backend))]
fn main() {
    eprintln!("build with --features native");
}
