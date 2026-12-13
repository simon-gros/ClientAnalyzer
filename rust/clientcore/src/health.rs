//! Per-region checks adapted from Screen Watcher's RegionHealth. An unchanged
//! frame is a diagnostic, not proof of failure: an idle backpack can be static.
use crate::image::Image;
use std::hash::{DefaultHasher, Hasher};

#[derive(Default)]
pub struct Health {
    last: Option<u64>,
    unchanged: u32,
    blank: u32,
}
impl Health {
    pub fn note(&mut self, frame: &Image) -> Option<&'static str> {
        let mut hash = DefaultHasher::new();
        hash.write(&frame.bgra);
        let digest = hash.finish();
        let flat = frame
            .bgra
            .chunks_exact(4)
            .all(|p| p[..3] == frame.bgra[..3]);
        self.blank = if flat {
            self.blank.saturating_add(1)
        } else {
            0
        };
        self.unchanged = if self.last == Some(digest) {
            self.unchanged.saturating_add(1)
        } else {
            0
        };
        self.last = Some(digest);
        if self.blank >= 30 {
            Some("Blank")
        } else if self.unchanged >= 120 {
            Some("Unchanged")
        } else {
            None
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_blank_static_and_recovered() {
        let mut h = Health::default();
        let mut img = Image::new(4, 4);
        for _ in 0..29 {
            assert_eq!(h.note(&img), None);
        }
        assert_eq!(h.note(&img), Some("Blank"));
        img.bgra[0] = 42;
        assert_eq!(h.note(&img), None);
        for _ in 0..119 {
            assert_eq!(h.note(&img), None);
        }
        assert_eq!(h.note(&img), Some("Unchanged"));
        img.bgra[1] = 7;
        assert_eq!(h.note(&img), None);
    }
}
