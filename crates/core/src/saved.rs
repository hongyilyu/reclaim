//! How a scan is written as JSON, or as anything else that can only hold text and has no times before 1970.
//!
//! Use it as `#[serde(with = "reclaim_core::saved")]` for a path or a time, also for several or for one that may be
//! missing.

use std::{
    ffi::OsString,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::PathBuf,
    time::{Duration, SystemTime},
};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

/// Something that serde can't write as it is.
pub trait Saved: Sized {
    /// What is written instead.
    type As: Serialize + for<'de> Deserialize<'de>;

    /// Turns it into that.
    fn save(&self) -> Self::As;

    /// Turns it back, or says nothing if it can't be.
    fn load(saved: Self::As) -> Option<Self>;
}

/// For serde.
///
/// # Errors
///
/// Fails if serde does.
pub fn serialize<T: Saved, S: Serializer>(value: &T, serializer: S) -> Result<S::Ok, S::Error> {
    value.save().serialize(serializer)
}

/// For serde.
///
/// # Errors
///
/// Fails if serde does, or if a time is out of reach.
pub fn deserialize<'de, T: Saved, D: Deserializer<'de>>(deserializer: D) -> Result<T, D::Error> {
    T::load(T::As::deserialize(deserializer)?).ok_or_else(|| D::Error::custom("a time that can't be"))
}

/// A path as text, or as bytes if it isn't.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum Path {
    /// Most are.
    Text(String),
    /// Linux allows any bytes in a name.
    Bytes(Vec<u8>),
}

impl Saved for PathBuf {
    type As = Path;

    fn save(&self) -> Path {
        let bytes = || Path::Bytes(self.as_os_str().as_bytes().to_vec());
        self.to_str().map_or_else(bytes, |text| Path::Text(text.to_owned()))
    }

    fn load(saved: Path) -> Option<Self> {
        Some(match saved {
            Path::Text(text) => text.into(),
            Path::Bytes(bytes) => OsString::from_vec(bytes).into(),
        })
    }
}

/// How far a time is from the start of 1970.
#[derive(Serialize, Deserialize)]
pub enum Time {
    /// Before that.
    Before(Duration),
    /// After that, which can be in the future too.
    After(Duration),
}

impl Saved for SystemTime {
    type As = Time;

    fn save(&self) -> Time {
        self.duration_since(Self::UNIX_EPOCH).map_or_else(|before| Time::Before(before.duration()), Time::After)
    }

    fn load(saved: Time) -> Option<Self> {
        match saved {
            Time::Before(duration) => Self::UNIX_EPOCH.checked_sub(duration),
            Time::After(duration) => Self::UNIX_EPOCH.checked_add(duration),
        }
    }
}

impl<T: Saved> Saved for Option<T> {
    type As = Option<T::As>;

    fn save(&self) -> Self::As {
        self.as_ref().map(T::save)
    }

    fn load(saved: Self::As) -> Option<Self> {
        saved.map_or(Some(None), |saved| T::load(saved).map(Some))
    }
}

impl<T: Saved> Saved for Vec<T> {
    type As = Vec<T::As>;

    fn save(&self) -> Self::As {
        self.iter().map(T::save).collect()
    }

    fn load(saved: Self::As) -> Option<Self> {
        saved.into_iter().map(T::load).collect()
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failed step must stop the test")]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize, PartialEq, Serialize)]
    struct Odd {
        #[serde(with = "crate::saved")]
        paths: Vec<PathBuf>,
        #[serde(with = "crate::saved")]
        times: Vec<SystemTime>,
        #[serde(with = "crate::saved")]
        nothing: Option<PathBuf>,
    }

    #[test]
    fn paths_that_are_not_text_and_times_before_1970_come_back() {
        let far = Duration::new(9_000_000_000, 1);
        let odd = Odd {
            paths: vec!["/a/\u{645}\n\\".into(), OsString::from_vec(b"/caf\xe9".to_vec()).into(), PathBuf::new()],
            times: vec![SystemTime::UNIX_EPOCH, SystemTime::UNIX_EPOCH - far, SystemTime::UNIX_EPOCH + far],
            nothing: None,
        };
        let json = serde_json::to_string(&odd).unwrap();
        assert_eq!(serde_json::from_str::<Odd>(&json).unwrap(), odd);
        assert!(json.contains("[47,99,97,102,233]"), "{json}");
    }

    #[test]
    fn a_time_out_of_reach_is_an_error() {
        let json = r#"{ "paths": [], "times": [{ "Before": { "secs": 18446744073709551615, "nanos": 0 } }], "nothing": null }"#;
        assert!(serde_json::from_str::<Odd>(json).unwrap_err().to_string().contains("a time that can't be"));
    }
}
