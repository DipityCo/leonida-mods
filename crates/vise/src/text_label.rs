//! VISE's text labels (`core/include/vise/text_labels.hpp`): give a game
//! text label (a localized text, named by the `joaat` hash of its label) a
//! mod's own words, and give it back the game's. Everywhere the game shows
//! that label shows the words. VISE keeps them until cleared or the game
//! exits, so a plugin that set any should clear them on its next start.
//!
//! These are VISE's own natives, so they are called through a [`NativeInvoker`].

use crate::{Error, In, Native, NativeHash, NativeInvoker, Out, Result};
use std::ffi::{CStr, CString};

// SAFETY: VISE's own natives, as `text_labels.hpp` has them. `GET` writes at
// most its last argument's bytes, which `NativeInvoker::text_label` gives it.
const SET: Native<fn(u32, In<CStr>) -> bool> = unsafe {
    Native::new("VISE::_SET_TEXT_LABEL", NativeHash(0x5649_5345_5458_4C31)).with_signature()
};
// SAFETY: as above.
const CLEAR: Native<fn(u32) -> bool> = unsafe {
    Native::new("VISE::_CLEAR_TEXT_LABEL", NativeHash(0x5649_5345_5458_4C30)).with_signature()
};
// SAFETY: as above.
const GET: Native<fn(u32, Out<Words>, i32) -> i32> = unsafe {
    Native::new("VISE::_GET_TEXT_LABEL", NativeHash(0x5649_5345_5458_4C47)).with_signature()
};

type Words = [u8; TEXT_LABEL_MAX + 1];

/// The longest words a label takes, in bytes (`text_label_max`).
pub const TEXT_LABEL_MAX: usize = 511;

impl NativeInvoker<'_> {
    /// Gives `label` these words (1 to [`TEXT_LABEL_MAX`] bytes of UTF-8,
    /// no NUL). True when the label exists and now shows them.
    pub fn set_text_label(self, label: u32, words: &str) -> Result<bool> {
        if words.is_empty() || words.len() > TEXT_LABEL_MAX {
            return Err(Error::msg(format!(
                "text label words must be 1 to {TEXT_LABEL_MAX} bytes, not {}",
                words.len()
            )));
        }
        let words = CString::new(words).map_err(Error::msg)?;
        self.call(SET, (label, words.as_c_str()))
    }

    /// Gives `label` the game's words back; true when it had words set.
    pub fn clear_text_label(self, label: u32) -> Result<bool> {
        self.call(CLEAR, label)
    }

    /// The game's own words for `label`, in the game's language (words a mod
    /// set left out); `None` when the label is not loaded or is not plain
    /// text.
    pub fn text_label(self, label: u32) -> Result<Option<String>> {
        let mut out: Words = [0; TEXT_LABEL_MAX + 1];
        let size = out.len() as i32;
        let len = self.call(GET, (label, &mut out, size))?;
        let len = usize::try_from(len).unwrap_or(0).min(TEXT_LABEL_MAX);
        Ok((len > 0).then(|| String::from_utf8_lossy(&out[..len]).into_owned()))
    }
}
