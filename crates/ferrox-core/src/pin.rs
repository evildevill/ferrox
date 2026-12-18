//! The PIN that locks files and folders: 6 to 8 digits.
//!
//! A PIN this short is only as strong as the key derivation behind it (see `ferrox_fs::vault`), so
//! the guesses an attacker tries first are refused: one digit repeated ("000000") and straight
//! runs ("123456", "87654321"). The text lives in memory that is wiped when the PIN is dropped,
//! and `Debug` never prints it.

use std::fmt;

use zeroize::Zeroizing;

pub const MIN_LEN: usize = 6;
pub const MAX_LEN: usize = 8;

#[derive(Clone)]
pub struct Pin(Zeroizing<String>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinError {
    NotDigits,
    TooShort,
    TooLong,
    TooSimple,
    Mismatch,
}

impl fmt::Display for PinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PinError::NotDigits => "Use digits only",
            PinError::TooShort => "Use at least 6 digits",
            PinError::TooLong => "Use at most 8 digits",
            PinError::TooSimple => "Too easy to guess: avoid repeated digits and runs like 123456",
            PinError::Mismatch => "The two PINs differ",
        })
    }
}

impl std::error::Error for PinError {}

impl Pin {
    /// A PIN for unlocking: only its form is checked (an old PIN stays usable even if the rules
    /// for new ones tighten).
    pub fn new(text: &str) -> Result<Self, PinError> {
        if !text.bytes().all(|b| b.is_ascii_digit()) {
            return Err(PinError::NotDigits);
        }
        match text.len() {
            n if n < MIN_LEN => Err(PinError::TooShort),
            n if n > MAX_LEN => Err(PinError::TooLong),
            _ => Ok(Pin(Zeroizing::new(text.to_owned()))),
        }
    }

    /// A PIN for locking: typed twice, and not one of the first guesses.
    pub fn choose(text: &str, again: &str) -> Result<Self, PinError> {
        let pin = Self::new(text)?;
        if is_simple(text.as_bytes()) {
            return Err(PinError::TooSimple);
        }
        if text != again {
            return Err(PinError::Mismatch);
        }
        Ok(pin)
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl fmt::Debug for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pin(<hidden>)")
    }
}

/// One digit repeated, or each digit one more (or one less) than the one before.
fn is_simple(d: &[u8]) -> bool {
    let steps = |delta: i16| d.windows(2).all(|w| i16::from(w[1]) - i16::from(w[0]) == delta);
    steps(0) || steps(1) || steps(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form() {
        assert!(Pin::new("482915").is_ok());
        assert!(Pin::new("48291573").is_ok());
        assert_eq!(Pin::new("48291").unwrap_err(), PinError::TooShort);
        assert_eq!(Pin::new("482915731").unwrap_err(), PinError::TooLong);
        assert_eq!(Pin::new("48a915").unwrap_err(), PinError::NotDigits);
        assert_eq!(Pin::new("48 915").unwrap_err(), PinError::NotDigits);
        // Other scripts' digits are not ASCII digits.
        assert_eq!(Pin::new("٤٨٢٩١٥").unwrap_err(), PinError::NotDigits);
    }

    #[test]
    fn choosing() {
        assert!(Pin::choose("482915", "482915").is_ok());
        assert_eq!(Pin::choose("482915", "482916").unwrap_err(), PinError::Mismatch);
        for weak in ["000000", "11111111", "123456", "3456789", "987654", "76543210"] {
            assert_eq!(Pin::choose(weak, weak).unwrap_err(), PinError::TooSimple, "{weak}");
        }
        // A weak PIN still unlocks what it locked before.
        assert!(Pin::new("123456").is_ok());
    }

    #[test]
    fn debug_hides_the_digits() {
        let pin = Pin::new("482915").unwrap();
        assert!(!format!("{pin:?}").contains("4829"));
    }
}
