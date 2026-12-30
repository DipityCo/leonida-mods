//! What to fit again after a shop's repair. The repair takes parts of a look off,
//! and the shop may then take the car without them for the player's own look, to
//! go back to after showing a kit. So whenever the car has only parts it came
//! with, those the repair took go on again.

/// What the car came with.
#[derive(Debug, Default)]
pub struct Look {
    parts: Vec<u32>,
    /// Those the repair took.
    taken: Vec<u32>,
    /// Whether nothing was changed since the shop let the car in: the first
    /// parts to go, with none in their place, are the repair's.
    repair_due: bool,
}

impl Look {
    /// A shop lets the car in, with the parts `on`.
    pub fn arrives(&mut self, on: &[u32]) {
        let same = self.is_only_on(on) && missing(&self.parts, on).all(|p| self.taken.contains(&p));
        if !same {
            self.parts = on.to_vec();
            self.taken.clear();
        }
        self.repair_due = true;
    }

    /// The parts to fit again now, with those `on` that are.
    pub fn refit(&mut self, on: &[u32]) -> Vec<u32> {
        if !self.is_only_on(on) {
            self.repair_due = false;
            return Vec::new();
        }
        let mut missing: Vec<u32> = missing(&self.parts, on).collect();
        if self.repair_due && !missing.is_empty() {
            log::info!("fitting what the shop's repair took: {missing:08x?}");
            self.taken.clone_from(&missing);
            self.repair_due = false;
        }
        missing.retain(|part| self.taken.contains(part));
        missing
    }

    /// Whether every part that is on came with the car, so that the shop shows
    /// nothing else.
    fn is_only_on(&self, on: &[u32]) -> bool {
        on.iter().all(|part| self.parts.contains(part))
    }
}

fn missing(parts: &[u32], on: &[u32]) -> impl Iterator<Item = u32> {
    parts.iter().filter(|part| !on.contains(part)).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: u32 = 1;
    const SPOILER: u32 = 2;
    const SKULL: u32 = 3;
    const FRUIT: u32 = 4;

    fn arrived() -> Look {
        let mut look = Look::default();
        look.arrives(&[BODY, SPOILER, SKULL]);
        look
    }

    #[test]
    fn what_the_repair_took_goes_back_on() {
        let mut look = arrived();
        assert_eq!(look.refit(&[BODY, SPOILER, SKULL]), []);
        assert_eq!(look.refit(&[BODY, SPOILER]), [SKULL]);
        assert_eq!(look.refit(&[BODY, SPOILER, SKULL]), []);
    }

    #[test]
    fn also_after_the_shop_showed_a_kit() {
        let mut look = arrived();
        look.refit(&[BODY, SPOILER]);
        assert_eq!(look.refit(&[BODY, FRUIT]), []);
        assert_eq!(look.refit(&[BODY, SPOILER]), [SKULL]);
        // The shop asks again as the car leaves, before the part is back.
        look.arrives(&[BODY, SPOILER]);
        assert_eq!(look.refit(&[BODY, SPOILER]), [SKULL]);
    }

    #[test]
    fn what_the_player_takes_off_stays_off() {
        let mut look = arrived();
        look.refit(&[BODY, SPOILER]);
        assert_eq!(look.refit(&[BODY, SKULL]), []);
    }

    #[test]
    fn a_bought_kit_is_the_new_look() {
        let mut look = arrived();
        look.refit(&[BODY, SPOILER]);
        look.arrives(&[BODY, FRUIT]);
        assert_eq!(look.refit(&[BODY]), [FRUIT]);
    }
}
