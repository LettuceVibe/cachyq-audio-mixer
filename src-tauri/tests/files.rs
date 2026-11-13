//! Group F, shell side: UI preferences (F-17 … F-23) and the autostart entry
//! (F-25, F-26) (chapter 90 §3.7; chapter 30 §5.6, §6.2, §7.7). Everything is
//! written into scratch directories.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use cachyq_protocol::product::{APP, APP_ID, APP_NAME};
use cachyq_protocol::{BandKind, EqBand, EqPreset, Look, Theme, UiPrefs};
use cachyq_shell::autostart::{self, AutostartEnv};
use cachyq_shell::prefs::{self, PrefsFile};

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("shell-files").join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn band(kind: BandKind, freq_hz: f64, gain_db: f64, q: f64) -> EqBand {
    EqBand { kind, freq_hz, gain_db, q }
}

fn bands(n: usize) -> Vec<EqBand> {
    let kinds = [BandKind::LowShelf, BandKind::Peak, BandKind::Peak, BandKind::HighShelf];
    (0..n).map(|i| band(*kinds.get(i).unwrap_or(&BandKind::Peak), 100.0 * (i + 1) as f64, 0.0, 1.0)).collect()
}

fn palette(n: usize, case: fn(String) -> String) -> Vec<String> {
    (0..n).map(|i| case(format!("#{:02x}fe{:02x}", i + 1, 255 - i))).collect()
}

fn some(s: &str) -> Option<String> {
    Some(s.to_string())
}

#[test]
fn f17_preferences_round_trip() {
    let file = PrefsFile::at(scratch("f17"));
    assert_eq!(file.load(), prefs::stock(), "no file: the stock record");
    let mut columns = BTreeMap::new();
    columns.insert("in:Mic".to_string(), Look { button_mute: some("#8844FF"), ..Look::default() });
    let mut fifth = bands(5);
    fifth[4].kind = BandKind::HighShelf;
    let request = UiPrefs {
        theme: Theme {
            knob_color: some("#33CCFF"),
            led_colors: palette(75, |s| s),
            button_b: some("#33FF66"),
            meter_top: some("#FF3399"),
            columns,
            ..Theme::default()
        },
        eq_presets: vec![
            EqPreset { name: "Podcast".into(), bands: bands(4) },
            EqPreset { name: "Vocal boost".into(), bands: fifth },
        ],
        ..UiPrefs::default()
    };
    let saved = file.save(request.clone()).expect("saves");
    assert_eq!(saved, prefs::clean(request));
    assert_eq!(saved.eq_presets[1].bands[4].kind, BandKind::Peak, "an extra band is a bell");
    assert_eq!(file.load(), saved);
    let text = fs::read_to_string(file.path()).unwrap();
    assert!(text.contains("Podcast") && text.contains("knobColor"), "{text}");
}

#[test]
fn f18_an_unparsable_file_is_set_aside() {
    let dir = scratch("f18");
    let file = PrefsFile::at(&dir);
    let broken = b"[theme\nknobColor = ";
    fs::write(dir.join("ui.toml.broken"), "an earlier copy").unwrap();
    fs::write(file.path(), broken).unwrap();
    assert_eq!(file.load(), prefs::stock());
    assert!(!file.path().exists());
    assert_eq!(fs::read(dir.join("ui.toml.broken")).unwrap(), broken);
}

#[test]
fn f19_bad_colours_are_dropped_on_load_and_save() {
    let file = PrefsFile::at(scratch("f19"));
    fs::write(file.path(), "[theme]\nknobColor = \"not a colour\"\nknobPointer = \"#fff\"\n").unwrap();
    let loaded = file.load();
    assert_eq!(loaded.theme.knob_color, None);
    assert_eq!(loaded.theme.knob_pointer, some("#FFFFFF"));
    let mut req = loaded.clone();
    req.theme.knob_color = some("javascript:alert(1)");
    let saved = file.save(req).unwrap();
    assert_eq!(saved.theme.knob_color, None);
    assert_eq!(file.load(), saved);
}

#[test]
fn f20_colour_strings() {
    assert_eq!(prefs::clean_colour("#ffb020"), some("#FFB020"));
    assert_eq!(prefs::clean_colour(" #AbC "), some("#AABBCC"));
    assert_eq!(prefs::clean_colour("#0f0"), some("#00FF00"));
    assert_eq!(prefs::clean_colour("#1a2b3c"), some("#1A2B3C"));
    assert_eq!(prefs::clean_colour(" #f0A "), some("#FF00AA"));
    for bad in ["#12", "", "#", "1a2b3c", "#1a2b3", "#1a2b3c4", "#zz0000", "blue", "#1a 2b3", "url(x)"] {
        assert_eq!(prefs::clean_colour(bad), None, "{bad:?}");
    }
}

#[test]
fn f21_palettes_are_kept_only_when_whole() {
    let ok = palette(75, |s| s.to_lowercase());
    let cleaned = prefs::clean_palette(&ok);
    assert_eq!(cleaned.len(), 75);
    assert_eq!(cleaned[0], "#01FEFF");
    assert!(cleaned.iter().all(|c| c == &c.to_uppercase()));
    assert!(prefs::clean_palette(&palette(74, |s| s)).is_empty());
    assert!(prefs::clean_palette(&palette(76, |s| s)).is_empty());
    let mut bogus = palette(75, |s| s);
    bogus[10] = "bogus".into();
    assert!(prefs::clean_palette(&bogus).is_empty());
}

#[test]
fn f22_presets_and_columns_are_cleaned() {
    let mut columns = BTreeMap::new();
    columns.insert("in:Guitar".to_string(), Look { knob_color: some("#0f0"), ..Look::default() });
    columns.insert("bus:Main".to_string(), Look { led_colors: palette(74, |s| s), button_mute: some("#00f"), ..Look::default() });
    columns.insert("in:Keys".to_string(), Look { knob_color: some("green"), ..Look::default() });
    columns.insert("channel:Guitar".to_string(), Look { knob_color: some("#123456"), ..Look::default() });
    columns.insert("in:".to_string(), Look { knob_color: some("#123456"), ..Look::default() });
    columns.insert("bus:".to_string(), Look { knob_color: some("#123456"), ..Look::default() });
    columns.insert(format!("bus:{}", "y".repeat(77)), Look { knob_color: some("#123456"), ..Look::default() });

    let mut first = bands(4);
    first[0] = band(BandKind::Peak, f64::INFINITY, f64::NAN, 0.0);
    first[3] = band(BandKind::LowShelf, 5.0, 30.0, 20.0);
    let p = prefs::clean(UiPrefs {
        theme: Theme { columns, ..Theme::default() },
        eq_presets: vec![
            EqPreset { name: " Vocals\u{1} ".into(), bands: first },
            EqPreset { name: "VOCALS".into(), bands: bands(4) },
            EqPreset { name: "\t".into(), bands: bands(4) },
            EqPreset { name: "Thin".into(), bands: bands(2) },
            EqPreset { name: "Wide".into(), bands: bands(15) },
            EqPreset { name: "ß".repeat(50), bands: bands(4) },
            EqPreset { name: "Twenty".into(), bands: bands(20) },
            EqPreset { name: "Three".into(), bands: bands(3) },
        ],
        ..UiPrefs::default()
    });
    let names: Vec<&str> = p.eq_presets.iter().map(|x| x.name.as_str()).collect();
    let fortyeight = "ß".repeat(48);
    assert_eq!(names, ["Vocals", "Wide", fortyeight.as_str(), "Twenty"]);
    assert_eq!(p.eq_presets[1].bands.len(), 12);
    assert_eq!(p.eq_presets[3].bands.len(), 12, "20 bands keep 12");
    let v = &p.eq_presets[0].bands;
    assert_eq!(v[0], band(BandKind::LowShelf, 1000.0, 0.0, 0.1));
    assert_eq!(v[3], band(BandKind::HighShelf, 20.0, 24.0, 10.0));
    assert_eq!(p.eq_presets[1].bands[4].kind, BandKind::Peak);

    let keys: Vec<&str> = p.theme.columns.keys().map(String::as_str).collect();
    assert_eq!(keys, ["bus:Main", "in:Guitar"]);
    let main = &p.theme.columns["bus:Main"];
    assert!(main.led_colors.is_empty());
    assert_eq!(main.button_mute, some("#0000FF"));
    assert_eq!(p.theme.columns["in:Guitar"].knob_color, some("#00FF00"));

    let many: BTreeMap<String, Look> =
        (0..300).map(|i| (format!("in:Col {i:03}"), Look { knob_color: some("#123456"), ..Look::default() })).collect();
    let kept = prefs::clean(UiPrefs { theme: Theme { columns: many.clone(), ..Theme::default() }, eq_presets: vec![], ..UiPrefs::default() });
    let expected: Vec<&String> = many.keys().take(256).collect();
    assert_eq!(kept.theme.columns.keys().collect::<Vec<_>>(), expected);
}

#[test]
fn f23_an_older_theme_loads() {
    let p = prefs::from_toml("[theme]\nknobColor = \"#112233\"\nledColors = []\n").expect("loads");
    assert_eq!(p.theme.knob_color, some("#112233"));
    assert_eq!(p.theme.knob_pointer, None);
    for c in [&p.theme.button_a, &p.theme.button_b, &p.theme.button_mute, &p.theme.button_solo] {
        assert_eq!(*c, None);
    }
    assert!(p.theme.columns.is_empty());
    assert_eq!(prefs::from_toml("").unwrap(), prefs::stock());
}

/// F-27: a `ui.toml` written before 2026-11-10 loads exactly as written, and a
/// save writes the same values back with no key for the three new buttons.
/// The text is inline: no test reads a real configuration directory.
#[test]
fn f27_an_older_file_keeps_every_colour() {
    let file = PrefsFile::at(scratch("f27"));
    let classic: Vec<String> = (0..75).map(|i| format!("\"#{:02X}{:02X}{:02X}\"", i, 2 * i, 3 * i)).collect();
    let text = format!(
        "[theme]\nknobColor = \"#FFB020\"\nbuttonMute = \"#E5484D\"\nmeterTop = \"#FF3399\"\nledColors = [{}]\n\n\
         [theme.columns.\"in:Mic\"]\nbuttonSolo = \"#0000FF\"\nledColors = []\n",
        classic.join(", ")
    );
    fs::write(file.path(), &text).unwrap();
    let loaded = file.load();
    assert_eq!(loaded.theme.knob_color, some("#FFB020"));
    assert_eq!(loaded.theme.button_mute, some("#E5484D"));
    assert_eq!(loaded.theme.meter_top, some("#FF3399"));
    assert_eq!(loaded.theme.led_colors.len(), 75);
    assert_eq!(loaded.theme.led_colors[2], "#020406");
    let mic = &loaded.theme.columns["in:Mic"];
    assert_eq!(mic.button_solo, some("#0000FF"));
    for c in [&loaded.theme.button_dyn, &loaded.theme.button_eq, &loaded.theme.button_color] {
        assert_eq!(*c, None, "app-wide new keys are unset");
    }
    for c in [&mic.button_dyn, &mic.button_eq, &mic.button_color] {
        assert_eq!(*c, None, "in:Mic new keys are unset");
    }
    let saved = file.save(loaded.clone()).unwrap();
    assert_eq!(saved, loaded);
    let written = fs::read_to_string(file.path()).unwrap();
    for key in ["buttonDyn", "buttonEq", "buttonColor"] {
        assert!(!written.contains(key), "{key} must not be written when unset: {written}");
    }
    assert_eq!(file.load(), loaded);
}

/// A hand-added ink key (`buttonMuteInk`, `buttonSoloInk`), app-wide or in a
/// column, loads without error, every other value is kept, and the next save
/// drops the keys (chapter 30 §5.6, "No ink fields"; owner decision 2026-11-10).
#[test]
fn f27_ink_keys_are_ignored_on_load_and_dropped_on_save() {
    let file = PrefsFile::at(scratch("f27_ink"));
    let text = "[theme]\nbuttonMute = \"#E5484D\"\nbuttonMuteInk = \"#1A0506\"\nbuttonSoloInk = \"#1A1002\"\nknobColor = \"#FFB020\"\n\n\
                [theme.columns.\"in:Mic\"]\nbuttonSolo = \"#0000FF\"\nbuttonSoloInk = \"#FFFFFF\"\n";
    fs::write(file.path(), text).unwrap();
    let loaded = file.load();
    assert!(!file.path().with_file_name("ui.toml.broken").exists(), "the file is not set aside");
    assert_eq!(loaded.theme.button_mute, some("#E5484D"));
    assert_eq!(loaded.theme.knob_color, some("#FFB020"));
    assert_eq!(loaded.theme.columns["in:Mic"].button_solo, some("#0000FF"));
    let saved = file.save(loaded.clone()).unwrap();
    assert_eq!(saved, loaded);
    let written = fs::read_to_string(file.path()).unwrap();
    assert!(!written.contains("Ink"), "the ink keys are dropped: {written}");
    assert_eq!(file.load(), loaded);
}

/// F-28: the three new colours are cleaned like the others.
#[test]
fn f28_the_new_button_colours_are_cleaned() {
    let file = PrefsFile::at(scratch("f28"));
    let mut columns = BTreeMap::new();
    columns.insert("bus:Main".to_string(), Look { button_dyn: some("#00f"), ..Look::default() });
    columns.insert("in:Vox".to_string(), Look { button_color: some("#8844ff"), ..Look::default() });
    columns.insert("in:Gone".to_string(), Look { button_eq: some("#12"), ..Look::default() });
    let request = UiPrefs {
        theme: Theme {
            button_dyn: some(" #0f0 "),
            button_eq: some("#12"),
            button_color: some("#8844ff"),
            columns,
            ..Theme::default()
        },
        eq_presets: vec![],
        ..UiPrefs::default()
    };
    let saved = file.save(request).unwrap();
    assert_eq!(saved.theme.button_dyn, some("#00FF00"));
    assert_eq!(saved.theme.button_eq, None);
    assert_eq!(saved.theme.button_color, some("#8844FF"));
    assert_eq!(saved.theme.columns["bus:Main"].button_dyn, some("#0000FF"));
    // A look with only buttonColor is kept; one whose only colour was invalid is dropped.
    assert_eq!(saved.theme.columns["in:Vox"].button_color, some("#8844FF"));
    assert!(!saved.theme.columns.contains_key("in:Gone"));
    assert_eq!(file.load(), saved);
    assert_eq!(PrefsFile::at(scratch("f28-none")).load().theme.button_dyn, None, "no file: all three unset");
}

#[test]
fn f25_exec_quoting() {
    let usr = format!("/usr/bin/{APP}");
    for (path, want) in [
        (usr.as_str(), usr.clone()),
        ("/opt/mixer-2/bin/run_me+x.bin", "/opt/mixer-2/bin/run_me+x.bin".to_string()),
        ("/opt/sam smith/bin/mixer", "\"/opt/sam smith/bin/mixer\"".to_string()),
        ("/my apps/$HOME", r#""/my apps/\\$HOME""#.to_string()),
        ("/my apps/\"q\"", r#""/my apps/\\"q\\"""#.to_string()),
        ("/x y\\z", r#""/x y\\\\z""#.to_string()),
        ("/50% off", "\"/50%% off\"".to_string()),
        ("/usr/local/bin/mixer-2_x", "/usr/local/bin/mixer-2_x".to_string()),
        ("/srv/my user/mixer", "\"/srv/my user/mixer\"".to_string()),
        ("/a b/$x", r#""/a b/\\$x""#.to_string()),
        ("/a b\\c", r#""/a b\\\\c""#.to_string()),
        ("/100% b", "\"/100%% b\"".to_string()),
        ("/a b/`x`", r#""/a b/\\`x\\`""#.to_string()),
    ] {
        assert_eq!(autostart::quote_exec(path), want, "{path:?}");
    }
}

fn env(root: &Path, flatpak: bool) -> AutostartEnv {
    AutostartEnv {
        xdg_config_home: Some(root.join("xdg").to_string_lossy().into_owned()),
        home: Some(root.join("home").to_string_lossy().into_owned()),
        flatpak_id: flatpak.then(|| APP_ID.to_string()),
        host_xdg_config_home: flatpak.then(|| root.join("hc").to_string_lossy().into_owned()),
        exe: PathBuf::from(format!("/usr/bin/{APP}")),
    }
}

#[test]
fn f26_autostart_entries() {
    let root = scratch("f26");
    let native = env(&root, false);
    autostart::set(&native, true).unwrap();
    let path = root.join("xdg/autostart").join(format!("{APP}.desktop"));
    assert_eq!(autostart::entry_path(&native).unwrap(), path);
    let lines: Vec<String> = fs::read_to_string(&path).unwrap().lines().map(str::to_string).collect();
    assert_eq!(
        lines,
        [
            "[Desktop Entry]".to_string(),
            "Type=Application".into(),
            format!("Name={APP_NAME}"),
            "Comment=Virtual audio mixer".into(),
            format!("Exec=/usr/bin/{APP} --minimized"),
            "Terminal=false".into(),
            "X-GNOME-Autostart-enabled=true".into(),
        ]
    );
    assert!(autostart::get(&native).unwrap());
    autostart::set(&native, false).unwrap();
    assert!(!path.exists());
    autostart::set(&native, false).expect("a second removal is not an error");
    assert!(!autostart::get(&native).unwrap());

    let flat = env(&root, true);
    autostart::set(&flat, true).unwrap();
    let fpath = root.join("hc/autostart").join(format!("{APP_ID}.desktop"));
    let text = fs::read_to_string(&fpath).unwrap();
    assert!(text.lines().any(|l| l == format!("Exec=flatpak run {APP_ID} --minimized")), "{text}");
    assert_eq!(text.lines().last().unwrap(), format!("X-Flatpak={APP_ID}"));
    assert!(autostart::get(&flat).unwrap());
    autostart::set(&flat, false).unwrap();
    assert!(!fpath.exists());

    let homeless = AutostartEnv { home: None, ..env(&root, false) };
    assert!(autostart::get(&homeless).is_err());
    assert!(autostart::set(&homeless, true).is_err());

    // Without XDG_CONFIG_HOME the entry lives under $HOME/.config.
    let plain = AutostartEnv { xdg_config_home: None, ..env(&root, false) };
    assert_eq!(autostart::entry_path(&plain).unwrap(), root.join("home/.config/autostart").join(format!("{APP}.desktop")));
}

/// F-30 and F-31: the MAIN APP colour and the dim are app-wide theme fields;
/// the dim is cleaned to unset (the stock dim), or to hundredths from 0 up to
/// 1. A 0 is kept: since 2026-11-11 unset means the stock 7 %, so "not dimmed"
/// has to be written down.
#[test]
fn f31_the_main_colour_and_the_dim_are_cleaned_and_kept() {
    let dim = |text: &str| prefs::from_toml(&format!("[theme]\nledColors = []\n{text}\n")).map(|p| prefs::clean(p).theme.main_dim);
    assert_eq!(dim("mainDim = 0.456"), Ok(Some(0.46)));
    assert_eq!(dim("mainDim = 0.5"), Ok(Some(0.5)));
    assert_eq!(dim("mainDim = 0.07"), Ok(Some(0.07)));
    assert_eq!(dim("mainDim = 1.7"), Ok(Some(1.0)));
    assert_eq!(dim("mainDim = 0.004"), Ok(Some(0.0)), "rounds to 0: not dimmed");
    for zero in ["mainDim = -0.2", "mainDim = 0", "mainDim = 0.0"] {
        assert_eq!(dim(zero), Ok(Some(0.0)), "{zero:?}");
    }
    for unset in ["mainDim = nan", ""] {
        assert_eq!(dim(unset), Ok(None), "{unset:?}");
    }
    // A 0 is written back, and loads as 0.
    let zero = prefs::clean(prefs::from_toml("[theme]\nledColors = []\nmainDim = 0\n").expect("loads"));
    let text = prefs::to_toml(&zero);
    assert!(text.contains("mainDim = 0"), "{text}");
    assert_eq!(prefs::clean(prefs::from_toml(&text).expect("loads")).theme.main_dim, Some(0.0));

    let p = prefs::clean(prefs::from_toml("[theme]\nledColors = []\nmainColor = \"#4da3ff\"\nmainDim = 0.25\n").expect("loads"));
    assert_eq!(p.theme.main_color, some("#4DA3FF"));
    assert_eq!(p.theme.main_dim, Some(0.25));
    // Written back with both keys; a stock theme writes neither.
    let text = prefs::to_toml(&p);
    assert!(text.contains("mainColor = \"#4DA3FF\"") && text.contains("mainDim = 0.25"), "{text}");
    let stock = prefs::to_toml(&prefs::stock());
    assert!(!stock.contains("mainColor") && !stock.contains("mainDim"), "{stock}");
    // An older theme has neither and loads unset.
    let old = prefs::from_toml("[theme]\nknobColor = \"#112233\"\nledColors = []\n").expect("loads");
    assert_eq!((old.theme.main_color, old.theme.main_dim), (None, None));
    // Not a colour: unset.
    let bad = prefs::clean(prefs::from_toml("[theme]\nledColors = []\nmainColor = \"green\"\n").expect("loads"));
    assert_eq!(bad.theme.main_color, None);
}

/// F-29: `work-areas.toml` is no longer used: the shell's sources never name it.
#[test]
fn f29_work_areas_toml_is_not_used() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for entry in fs::read_dir(&src).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "rs") {
            let text = fs::read_to_string(&path).unwrap();
            assert!(!text.contains("work-areas"), "{} names work-areas.toml", path.display());
        }
    }
}

/// S-24: the launcher entry is the short "CachyQ" with the generic name
/// "Virtual Audio Mixer" (owner request, 2026-11-11); the metainfo keeps the
/// full product name.
#[test]
fn s24_the_launcher_entry_is_named_cachyq() {
    let entry = include_str!("../../packaging/flatpak/io.github.LettuceVibe.CachyQ.desktop");
    let lines: Vec<&str> = entry.lines().collect();
    assert!(lines.contains(&"Name=CachyQ"), "{entry}");
    assert!(lines.contains(&"GenericName=Virtual Audio Mixer"), "{entry}");
    assert_eq!(lines.iter().filter(|l| l.starts_with("Name=")).count(), 1);
    let metainfo = include_str!("../../packaging/flatpak/io.github.LettuceVibe.CachyQ.metainfo.xml");
    assert!(metainfo.contains(&format!("<name>{}</name>", cachyq_protocol::product::APP_NAME)), "{metainfo}");
}

/// The Easy route record (owner request, 2026-11-12): only input columns are
/// kept, key names are trimmed and checked, and an entry with nothing but
/// stock values is dropped; the switch itself round-trips.
#[test]
fn easy_route_is_cleaned_and_kept() {
    use cachyq_protocol::{EasyRoute, StripKeys};
    let mut strips = std::collections::BTreeMap::new();
    let keys = |m: Option<&str>| StripKeys { mute_hold: true, mute_key: m.map(str::to_string), ..StripKeys::default() };
    strips.insert("in:Discord".to_string(), keys(Some(" Ctrl+KeyM ")));
    strips.insert("bus:Main".to_string(), keys(Some("KeyB")));
    strips.insert("in:".to_string(), keys(None));
    strips.insert("in:Plain".to_string(), StripKeys::default());
    strips.insert("in:Bad".to_string(), StripKeys { solo_key: Some("a\u{7}".into()), ..StripKeys::default() });
    let p = prefs::clean(UiPrefs { easy_route: EasyRoute { on: true, strips }, ..UiPrefs::default() });
    assert!(p.easy_route.on);
    assert_eq!(p.easy_route.strips.keys().collect::<Vec<_>>(), ["in:Discord"]);
    assert_eq!(p.easy_route.strips["in:Discord"].mute_key.as_deref(), Some("Ctrl+KeyM"));
    let back = prefs::clean(prefs::from_toml(&prefs::to_toml(&p)).expect("loads"));
    assert_eq!(back, p);
    // An older file has no Easy route and loads with it off.
    assert_eq!(prefs::from_toml("[theme]\nledColors = []\n").expect("loads").easy_route, EasyRoute::default());
}
