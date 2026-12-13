use clientcore::{engine::{Engine, Options}, image::Image};
use std::path::Path;

fn load(profile: &str) -> Engine {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profiles").join(profile);
    // Force OCR initialization to fail without downloading models.
    let options = Options { ocr_engine: Some("unavailable".into()), ..Default::default() };
    Engine::load(&path, &options).unwrap()
}

#[test]
fn pixel_profile_snapshots_follow_current_frame() {
    let mut engine = load("demo/indicator.json");
    let regions = engine.regions(4, 4);
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].0, "lamp");
    for (time, red, expected) in [(0.0, 255, "Player|Lit|Pixels=16"), (1.0, 0, "Player|Pixels=0")] {
        let pixels = [0, 0, red, 255].repeat(16);
        engine.set_frame("lamp", Image::from_bgra(4, 4, 16, &pixels).unwrap());
        assert_eq!(engine.step(time).snapshot.as_deref(), Some(expected));
    }
    assert_eq!(engine.step(2.0).snapshot.as_deref(), Some("Player"));
}

#[test]
fn no_ocr_keeps_inventory_but_disables_chat_dependent_alerts() {
    let engine = load("runescape3/skills/thieving.json");
    assert!(engine.warnings.iter().any(|w| w.contains("OCR unavailable")));
    assert!(engine.modes.contains_key("backpack"));
    assert!(!engine.modes.contains_key("chat_tail"));
    assert!(!engine.modes.contains_key("activity_icon"));
    assert!(engine.profile.rules.iter().filter(|r| r.enabled).all(|r| r.corroborate_region.is_none()));
}
