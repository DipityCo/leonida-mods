//! Human-readable labels for slot and category hashes.
//!
//! The first group are the 15 names VISE recovered from the 1.0.2.1 binary.
//! The rest are words that hash to slots and categories seen in game.

use vise::joaat;

const NAMES: &[&str] = &[
    // Confirmed (docs/re-deep/player-swap-and-mods-1.0.2.1.md §2.5).
    "CHASSIS",
    "UTILITY",
    "PROPSET_EXTERIOR",
    "PROPSET_INTERIOR",
    "INTERIOR_PROPSET",
    "INTERIOR",
    "INTERIOR_ACCESSORIES",
    "CARGO",
    "ROOF",
    "CONVERTIBLE_ROOF",
    "BOOST",
    "TRACKER",
    "PAINT1_COLOUR",
    "PAINT2_COLOUR",
    "PAINT3_COLOUR",
    // Slots of standout parts.
    "BRAKEDISCS",
    "SPLITTER",
    "BUMPER_R",
    "INDUCTION",
    "EXHAUST_VFX",
    "LIGHT_TINT_FRONT",
    "RESPRAY_EXT_MIRRORS",
    "RESPRAY_EXT_ROOF",
    "RESPRAY_EXT_SPOILER_BODY",
    "RESPRAY_EXT_BUMPER_F",
    "RESPRAY_EXT_BUMPER_R",
    "RESPRAY_EXT_BONNET",
    "RESPRAY_ENG_EXH_TIPS",
    "RESPRAY_INT_STITCHING",
    "RESPRAY_WHEEL_BRAKE_CALIPER",
    // Pro Builds > Full Kits lists this slot's items.
    "BODY_KIT",
    "PAINT1_TYPE",
    "PAINT1_SPECULAR",
    "PAINT2_TYPE",
    "PAINT3_TYPE",
    // Others seen in game.
    "LIVERY",
    "PAINT4_COLOUR",
    "WHEELS",
    "RIMS",
    "TYRES",
    "SPOILER",
    "SKIRTS",
    "EXHAUST",
    "BONNET",
    "ENGINE",
    "BRAKES",
    "TRANSMISSION",
    "SUSPENSION",
    "WINDOWS",
    "SEATS",
    "BADGES",
];

/// The name whose `joaat` equals `hash`, if one is known.
pub fn label(hash: u32) -> Option<&'static str> {
    NAMES.iter().copied().find(|name| joaat(name) == hash)
}

/// `0x1234abcd` or `0x1234abcd (NAME)`.
pub fn hash_with_label(hash: u32) -> String {
    match label(hash) {
        Some(name) => format!("{hash:#010x} ({name})"),
        None => format!("{hash:#010x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_confirmed_slots() {
        assert_eq!(label(0xD418625E), Some("CHASSIS"));
        assert_eq!(label(0x8C570222), Some("TRACKER"));
        assert_eq!(hash_with_label(0x96853611), "0x96853611 (PAINT2_COLOUR)");
        assert_eq!(hash_with_label(1), "0x00000001");
    }

    #[test]
    fn labels_standout_slots() {
        // Slots and parts the game reported for Purple Drank and Black Widow.
        assert_eq!(label(0x814a_6407), Some("BRAKEDISCS"));
        assert_eq!(label(0x473d_dc0c), Some("SPLITTER"));
        assert_eq!(label(0x25a8_7527), Some("RESPRAY_INT_STITCHING"));
        assert_eq!(label(0x0c11_ae5a), Some("RESPRAY_EXT_BUMPER_F"));
        assert_eq!(label(0xfdb5_08cb), Some("PAINT1_COLOUR"));
        assert_eq!(label(0xc22b_0bd3), Some("PAINT1_TYPE"));
        assert_eq!(label(0xace6_8306), Some("PAINT1_SPECULAR"));
        assert_eq!(label(0x1fd5_96cb), Some("PAINT2_TYPE"));
        assert_eq!(label(0xdd9e_4400), Some("PAINT3_TYPE"));
        assert_eq!(label(0xe6de_018f), Some("SUSPENSION"));
        assert_eq!(label(0x9bbf_b64c), Some("BODY_KIT"));
    }

    #[test]
    fn names_are_unique_hashes() {
        for (i, a) in NAMES.iter().enumerate() {
            for b in &NAMES[i + 1..] {
                assert_ne!(joaat(a), joaat(b), "{a} and {b} collide");
            }
        }
    }
}
